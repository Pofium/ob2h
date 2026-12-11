//! MCP-сервер (stdio transport). Обработка JSON-RPC запросов и вызов инструментов.

use std::sync::Arc;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::sync::Mutex;
use tracing::info;

use super::protocol::{
    JsonRpcError, JsonRpcRequest, JsonRpcResponse, McpContent, McpToolCallResult,
};
use super::tools::list_tools;
use crate::backup::BackupManager;
use crate::config::Settings;
use crate::consolidator::{Consolidator, PendingSession};
use crate::db::{utcnow, Database};
use crate::dream::Dream;
use crate::embedding::EmbeddingProvider;
use crate::extractor::{split_into_chunks, Extractor};
use crate::graph::GraphService;
use crate::ingest::read_document;
use crate::llm::SwappableLLM;
use crate::memory::MemoryService;
use crate::project::ProjectService;
use crate::vector::serialize_q;
use crate::workspace::{GitStore, Workspace};

pub struct AppContext {
    pub settings: Settings,
    pub db: Database,
    pub embedder: Arc<dyn EmbeddingProvider>,
    pub memory: Arc<MemoryService>,
    pub workspace: Arc<Workspace>,
    pub gitstore: Arc<GitStore>,
    pub llm: Arc<SwappableLLM>,
    pub consolidator: Arc<Consolidator>,
    pub pending_session: Arc<Mutex<PendingSession>>,
    pub graph: Arc<GraphService>,
    pub project: Arc<ProjectService>,
    pub dream: Arc<Dream>,
    pub backup: Arc<BackupManager>,
    pub sync: Arc<crate::sync::SyncManager>,
    pub ralph: Arc<crate::ralph::RalphService>,
    pub secrets: Arc<crate::secrets::SecretsService>,
    pub lessons: Arc<crate::lifecycle::LessonsService>,
    pub slots: Arc<crate::lifecycle::SlotsService>,
    pub dream_lock: Arc<Mutex<()>>,
    pub active_workspace: Arc<tokio::sync::RwLock<Option<std::path::PathBuf>>>,
    pub active_project_id: Arc<tokio::sync::RwLock<Option<String>>>,
    pub watcher: Arc<crate::project::ProjectWatcher>,
    /// Фоновые AST-сканы (project_scan без таймаута MCP-клиента).
    pub scan_jobs: Arc<crate::project::ScanJobManager>,
    /// Буферизованная телеметрия обращений для U-PPR (Ф73.3).
    pub telemetry: Arc<crate::graph::telemetry::AccessTelemetryBuffer>,
}

pub struct McpServer {
    ctx: Arc<AppContext>,
}

fn parse_file_uri(uri: &str) -> Option<std::path::PathBuf> {
    let s = uri.trim();
    let stripped = if let Some(p) = s.strip_prefix("file:///") {
        p
    } else {
        s.strip_prefix("file://")?
    };

    let mut res = String::new();
    let mut chars = stripped.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '%' {
            let h1 = chars.next();
            let h2 = chars.next();
            if let (Some(c1), Some(c2)) = (h1, h2) {
                let hex_str = format!("{}{}", c1, c2);
                if let Ok(b) = u8::from_str_radix(&hex_str, 16) {
                    res.push(b as char);
                    continue;
                }
                res.push('%');
                res.push(c1);
                res.push(c2);
            } else {
                res.push('%');
                if let Some(c1) = h1 {
                    res.push(c1);
                }
            }
        } else {
            res.push(c);
        }
    }

    Some(std::path::PathBuf::from(res))
}

impl McpServer {
    pub fn new(ctx: Arc<AppContext>) -> Self {
        Self { ctx }
    }

    /// Ф65: проект слота — явный аргумент `project` или активный проект сессии.
    async fn slot_project(&self, args: &serde_json::Value) -> Option<String> {
        args.get("project")
            .and_then(|v| v.as_str())
            .filter(|s| !s.is_empty())
            .map(String::from)
            .or_else(|| {
                self.ctx
                    .active_project_id
                    .try_read()
                    .ok()
                    .and_then(|g| g.clone())
            })
    }

    /// Ф68: fail-open запись в аудит-леджер — ошибка аудита не валит операцию.
    fn audit_op(
        &self,
        action: &str,
        targets: Vec<String>,
        details: serde_json::Value,
        tool: &str,
    ) {
        let _ = self.ctx.db.with_conn(|conn| {
            crate::lifecycle::audit::record(conn, "agent", action, &targets, details, tool)
        });
    }
}

/// Операция secrets_set/secrets_get для [`McpServer::secrets_op_with_pin_dialog`].
enum SecretsOp<'a> {
    Set {
        name: &'a str,
        value: &'a str,
        hint: Option<&'a str>,
    },
    Get {
        name: &'a str,
    },
}

impl McpServer {
    /// Выполнить операцию без диалога (аудит — только при успехе, Ф68/ADR-21:
    /// имена, никогда значения).
    fn run_secrets_op(&self, op: &SecretsOp<'_>) -> Result<String, String> {
        match op {
            SecretsOp::Set { name, value, hint } => {
                self.ctx
                    .secrets
                    .set(name, value, *hint)
                    .map(|_| {
                        self.audit_op(
                            "secrets_set",
                            vec![(*name).to_string()],
                            serde_json::json!({ "hint": hint }),
                            "secrets_set",
                        );
                        format!("✓ Секрет \"{name}\" успешно зашифрован и сохранен")
                    })
                    .map_err(|e| e.to_string())
            }
            SecretsOp::Get { name } => self
                .ctx
                .secrets
                .get(name)
                .map(|val| {
                    self.audit_op(
                        "secrets_get",
                        vec![(*name).to_string()],
                        serde_json::json!({}),
                        "secrets_get",
                    );
                    val.to_string()
                })
                .map_err(|e| e.to_string()),
        }
    }

    /// Issue #1: `secrets_set`/`secrets_get` при locked сейфе — PIN-диалог
    /// через spawn-хелпер `ob2h secrets ask-pin` (гейт: gui-сборка +
    /// `OB2H_PIN_GUI!=0`; таймаут `OB2H_PIN_TIMEOUT_SECS`). PIN вводится
    /// локально в окне — через MCP/LLM/чат не проходит (ADR-18); в аудит
    /// попадает только имя операции (ADR-21). Headless/отмена/таймаут
    /// возвращают контракт v2.0.0 (locked-ошибка с подсказкой про CLI);
    /// отмена — `[Error] ввод PIN отменён пользователем` без ретраев окна.
    async fn secrets_op_with_pin_dialog(&self, op: SecretsOp<'_>) -> String {
        match self.run_secrets_op(&op) {
            Ok(msg) => msg,
            Err(err) => {
                // Диалог имеет смысл только при locked; иные ошибки — как раньше.
                if !err.contains("secrets locked") {
                    return err;
                }
                let outcome = crate::secrets::pin_spawn::prompt_pin_via_helper().await;
                match crate::secrets::dialog_decision(&outcome, &err) {
                    Ok(pin) => {
                        // verifier-проверка PIN + сессия с новым TTL; неверный
                        // PIN — контрактная ошибка «неверный PIN-код».
                        if let Err(e) = self.ctx.secrets.unlock(&pin) {
                            return e.to_string();
                        }
                        match self.run_secrets_op(&op) {
                            Ok(msg) => msg,
                            Err(e) => e,
                        }
                    }
                    Err(msg) => msg,
                }
            }
        }
    }

    pub fn truncate(&self, text: &str) -> String {
        let max_chars = self.ctx.settings.max_tool_output_chars;
        if text.chars().count() <= max_chars {
            text.to_string()
        } else {
            let truncated: String = text.chars().take(max_chars).collect();
            format!("{truncated}…[truncated]")
        }
    }

    pub async fn run_stdio(self: Arc<Self>) -> anyhow::Result<()> {
        // Ф35.2/30.3: ночной bench-прогон с записью в history.jsonl
        tokio::spawn(crate::cli::bench_history::nightly_loop(self.ctx.clone()));

        let stdin = tokio::io::stdin();
        let stdout = Arc::new(tokio::sync::Mutex::new(tokio::io::stdout()));
        let mut reader = BufReader::new(stdin).lines();

        info!("MCP Stdio Server running, waiting for JSON-RPC messages...");

        let mut tasks = tokio::task::JoinSet::new();

        while let Some(line) = reader.next_line().await? {
            let line_str = line.trim();
            if line_str.is_empty() {
                continue;
            }

            let req: JsonRpcRequest = match serde_json::from_str(line_str) {
                Ok(r) => r,
                Err(e) => {
                    let resp = JsonRpcResponse {
                        jsonrpc: "2.0".to_string(),
                        id: None,
                        result: None,
                        error: Some(JsonRpcError {
                            code: -32700,
                            message: format!("Parse error: {e}"),
                            data: None,
                        }),
                    };
                    let resp_str = serde_json::to_string(&resp)?;
                    let mut out = stdout.lock().await;
                    out.write_all(resp_str.as_bytes()).await?;
                    out.write_all(b"\n").await?;
                    out.flush().await?;
                    continue;
                }
            };

            // Каждый запрос обрабатываем в отдельной задаче: пока выполняется
            // долгий tools/call (knowledge_extract, dream_run), сервер продолжает
            // читать stdin и отвечает на ping — иначе keepalive-клиента (Hermes)
            // рвёт соединение («Connection closed» на вызовах >30с).
            let this = self.clone();
            let out = stdout.clone();
            tasks.spawn(async move {
                let response = this.handle_request(req).await;
                if let Some(resp) = response {
                    if let Ok(resp_str) = serde_json::to_string(&resp) {
                        let mut o = out.lock().await;
                        let _ = o.write_all(resp_str.as_bytes()).await;
                        let _ = o.write_all(b"\n").await;
                        let _ = o.flush().await;
                    }
                }
            });

            // Периодически вычищаем завершившиеся задачи, чтобы не копить.
            if tasks.len() >= 64 {
                while tasks.join_next().await.is_some() {}
            }
        }

        // stdin закрыт — дожидаемся хвостовых задач.
        while tasks.join_next().await.is_some() {}

        // Ф73.3: сброс буферизованной телеметрии и усечение WAL при graceful shutdown.
        let _ = self.ctx.telemetry.flush(&self.ctx.db);
        let _ = crate::graph::telemetry::wal_maintenance(&self.ctx.db);

        Ok(())
    }

    pub async fn handle_request(&self, req: JsonRpcRequest) -> Option<JsonRpcResponse> {
        let id = req.id.clone();
        match req.method.as_str() {
            "initialize" => {
                // Автоматическое определение рабочей директории сессии агента
                let mut detected_path: Option<std::path::PathBuf> = None;

                if let Some(params) = &req.params {
                    // 0. Кто подключился: автоподхват основной LLM harness-системы
                    //    (приоритет снабжения: явный OB2H_LLM_* > harness > локальная).
                    if let Some(info) = params.get("clientInfo") {
                        let cname = info
                            .get("name")
                            .and_then(|v| v.as_str())
                            .unwrap_or("unknown");
                        let cver = info.get("version").and_then(|v| v.as_str()).unwrap_or("");
                        info!("MCP client connected: {cname} {cver}");
                        let detect_enabled = std::env::var("OB2H_LLM_HARNESS_DETECT")
                            .map(|v| v != "0" && v.to_lowercase() != "false")
                            .unwrap_or(true);
                        if detect_enabled && !self.ctx.settings.llm_key_explicit {
                            if let Some(h) =
                                crate::llm::harness::detect(cname, &self.ctx.settings.data_dir)
                            {
                                info!(
                                    "LLM переключён на основную модель harness '{cname}': \
                                     model={}, base_url={} ({})",
                                    h.model, h.base_url, h.source
                                );
                                self.ctx.llm.swap(Arc::new(crate::llm::OpenAIClient::new(
                                    &h.base_url,
                                    &h.api_key,
                                    &h.model,
                                    self.ctx.settings.llm_timeout_secs,
                                    self.ctx.settings.llm_max_retries,
                                )));
                            }
                        }
                    }

                    // 1. Проверяем workspaceFolders
                    if let Some(folders) = params.get("workspaceFolders").and_then(|v| v.as_array())
                    {
                        for f in folders {
                            if let Some(uri) = f.get("uri").and_then(|u| u.as_str()) {
                                if let Some(p) = parse_file_uri(uri) {
                                    detected_path = Some(p);
                                    break;
                                }
                            }
                        }
                    }

                    // 2. Проверяем rootUri
                    if detected_path.is_none() {
                        if let Some(uri) = params.get("rootUri").and_then(|u| u.as_str()) {
                            detected_path = parse_file_uri(uri);
                        }
                    }

                    // 3. Проверяем rootPath
                    if detected_path.is_none() {
                        if let Some(path_str) = params.get("rootPath").and_then(|p| p.as_str()) {
                            detected_path = Some(std::path::PathBuf::from(path_str));
                        }
                    }
                }

                // 4. Fallback на std::env::current_dir()
                let target_dir = detected_path.unwrap_or_else(|| {
                    std::env::current_dir().unwrap_or_else(|_| std::path::PathBuf::from("."))
                });

                // Zero-Config: автодетект и регистрация проекта
                if let Ok(project) = self.ctx.project.auto_register_or_detect(&target_dir) {
                    *self.ctx.active_workspace.write().await =
                        Some(std::path::PathBuf::from(&project.root_path));
                    *self.ctx.active_project_id.write().await = Some(project.id.clone());
                    info!(
                        "Zero-Config: MCP-сессия привязана к проекту '{}' ({})",
                        project.name, project.id
                    );

                    if self.ctx.settings.watcher_enabled {
                        let watcher = self.ctx.watcher.clone();
                        let pid = project.id.clone();
                        let proot = std::path::PathBuf::from(&project.root_path);
                        tokio::spawn(async move {
                            if let Err(e) = watcher.switch_project(&pid, &proot).await {
                                tracing::warn!(
                                    "FileWatcher: не удалось активировать для {}: {e}",
                                    pid
                                );
                            }
                        });
                    }
                }

                let result = serde_json::json!({
                    "protocolVersion": "2024-11-05",
                    "capabilities": {
                        "tools": { "listChanged": false },
                        "resources": { "subscribe": false, "listChanged": false },
                        "prompts": { "listChanged": false }
                    },
                    "serverInfo": {
                        "name": "ob2h",
                        "version": env!("CARGO_PKG_VERSION")
                    }
                });
                Some(JsonRpcResponse {
                    jsonrpc: "2.0".to_string(),
                    id,
                    result: Some(result),
                    error: None,
                })
            }
            "notifications/initialized" | "initialized" => None,
            "ping" => Some(JsonRpcResponse {
                jsonrpc: "2.0".to_string(),
                id,
                result: Some(serde_json::json!({})),
                error: None,
            }),
            "tools/list" => {
                let tools = list_tools();
                // Ф35.3: аннотации (readOnlyHint/destructiveHint) — harness-подсказки;
                // добавляются на сериализацию, структура McpToolDef не меняется.
                let mut tools: Vec<serde_json::Value> = tools
                    .iter()
                    .map(|t| {
                        let mut v =
                            serde_json::to_value(t).unwrap_or_else(|_| serde_json::json!({}));
                        if let Some(ann) = super::tools::annotations_for(&t.name) {
                            v["annotations"] = ann;
                        }
                        v
                    })
                    .collect();
                // Стабильный детерминированный порядок инструментов по имени для оптимизации prompt cache LLM (MCP 2026)
                tools.sort_by(|a, b| {
                    let name_a = a.get("name").and_then(|n| n.as_str()).unwrap_or("");
                    let name_b = b.get("name").and_then(|n| n.as_str()).unwrap_or("");
                    name_a.cmp(name_b)
                });
                let result = serde_json::json!({ "tools": tools });
                Some(JsonRpcResponse {
                    jsonrpc: "2.0".to_string(),
                    id,
                    result: Some(result),
                    error: None,
                })
            }
            "resources/list" => {
                let resources = serde_json::json!({
                    "resources": [
                        {
                            "uri": "project://current/overview",
                            "name": "Архитектурный дайджест активного проекта",
                            "description": "Сводный отчет о стеке, метриках кодовой базы и ключевых хабах связности",
                            "mimeType": "text/markdown"
                        },
                        {
                            "uri": "project://current/god-nodes",
                            "name": "Ключевые узлы связности (God Nodes)",
                            "description": "Список наиболее связных структур, классов и модулей текущего проекта",
                            "mimeType": "text/markdown"
                        },
                        {
                            "uri": "project://current/schema",
                            "name": "Схема данных проекта (Таблицы и DDL)",
                            "description": "Таблицы БД, поля и связи, извлеченные из SQL-миграций и моделей",
                            "mimeType": "text/markdown"
                        },
                        {
                            "uri": "project://current/blast-radius",
                            "name": "Edit-time blast radius (warn-only, Ф38)",
                            "description": "Последний изменённый символ и его callers (TTL 30 мин). Пусто, если OB2H_EDIT_BLAST!=warn или hint протух",
                            "mimeType": "text/plain"
                        },
                        {
                            "uri": "memory://context",
                            "name": "Долговременный контекст и профиль пользователя",
                            "description": "Ключевые системные знания агента, предпочтения разработчика и важные факты",
                            "mimeType": "text/markdown"
                        }
                    ]
                });
                Some(JsonRpcResponse {
                    jsonrpc: "2.0".to_string(),
                    id,
                    result: Some(resources),
                    error: None,
                })
            }
            "resources/read" => {
                let params = req.params.unwrap_or(serde_json::json!({}));
                let uri = params.get("uri").and_then(|v| v.as_str()).unwrap_or("");
                let active_proj = self.ctx.active_project_id.read().await.clone();
                let (text, mime_type) = self.read_resource(uri, active_proj.as_deref()).await;

                let result = serde_json::json!({
                    "contents": [
                        {
                            "uri": uri,
                            "mimeType": mime_type,
                            "text": text
                        }
                    ]
                });
                Some(JsonRpcResponse {
                    jsonrpc: "2.0".to_string(),
                    id,
                    result: Some(result),
                    error: None,
                })
            }
            "prompts/list" => {
                let prompts = serde_json::json!({
                    "prompts": [
                        {
                            "name": "explain_component",
                            "description": "Построить детальное контекстное объяснение компонента проекта с учетом входящих и исходящих связей",
                            "arguments": [
                                {
                                    "name": "component_name",
                                    "description": "Имя функции, структуры, класса или модуля проекта",
                                    "required": true
                                }
                            ]
                        },
                        {
                            "name": "plan_feature",
                            "description": "Сгенерировать архитектурный план внедрения новой фичи с учетом техстека и ключевых хабов проекта",
                            "arguments": [
                                {
                                    "name": "task_description",
                                    "description": "Описание задачи или новой функциональности",
                                    "required": true
                                }
                            ]
                        }
                    ]
                });
                Some(JsonRpcResponse {
                    jsonrpc: "2.0".to_string(),
                    id,
                    result: Some(prompts),
                    error: None,
                })
            }
            "prompts/get" => {
                let params = req.params.unwrap_or(serde_json::json!({}));
                let prompt_name = params.get("name").and_then(|v| v.as_str()).unwrap_or("");
                let args = params
                    .get("arguments")
                    .cloned()
                    .unwrap_or(serde_json::json!({}));
                let active_proj = self.ctx.active_project_id.read().await.clone();

                let prompt_result = self
                    .get_prompt(prompt_name, &args, active_proj.as_deref())
                    .await;

                Some(JsonRpcResponse {
                    jsonrpc: "2.0".to_string(),
                    id,
                    result: Some(prompt_result),
                    error: None,
                })
            }
            "tools/call" => {
                let params = req.params.unwrap_or(serde_json::json!({}));
                let tool_name = params.get("name").and_then(|v| v.as_str()).unwrap_or("");
                let mut args = params
                    .get("arguments")
                    .cloned()
                    .unwrap_or(serde_json::json!({}));

                // Автоматическая подстановка active_project_id, если аргумент не передан
                if let Some(active_id) = self.ctx.active_project_id.read().await.as_ref() {
                    if let Some(obj) = args.as_object_mut() {
                        let needs_project_id = match tool_name {
                            "memory_save"
                            | "memory_search"
                            | "memory_update"
                            | "memory_context"
                            | "session_log"
                            | "session_ingest"
                            | "knowledge_extract"
                            | "graph_search"
                            | "graph_reason"
                            | "graph_stats"
                            | "project_context"
                            | "project_graph_search"
                            | "project_report" => true,
                            "project_scan" | "project_scan_status" => !obj.contains_key("id"),
                            _ => false,
                        };

                        if needs_project_id {
                            let empty = obj
                                .get("project_id")
                                .and_then(|v| v.as_str())
                                .is_none_or(|s| s.is_empty());
                            if empty {
                                obj.insert(
                                    "project_id".to_string(),
                                    serde_json::Value::String(active_id.clone()),
                                );
                            }
                            if tool_name == "project_scan"
                                || tool_name == "project_scan_status"
                                || tool_name == "project_context"
                                || tool_name == "project_graph_search"
                                || tool_name == "project_report"
                            {
                                let id_empty = obj
                                    .get("id")
                                    .and_then(|v| v.as_str())
                                    .is_none_or(|s| s.is_empty());
                                if id_empty {
                                    obj.insert(
                                        "id".to_string(),
                                        serde_json::Value::String(active_id.clone()),
                                    );
                                }
                            }
                        }
                    }
                }

                let output = self.call_tool(tool_name, args).await;
                let truncated_output = self.truncate(&output);

                let is_error = output.starts_with("[Error]");
                let tool_res = McpToolCallResult {
                    content: vec![McpContent {
                        content_type: "text".to_string(),
                        text: truncated_output,
                    }],
                    is_error: if is_error { Some(true) } else { None },
                };

                Some(JsonRpcResponse {
                    jsonrpc: "2.0".to_string(),
                    id,
                    result: Some(serde_json::to_value(tool_res).unwrap()),
                    error: None,
                })
            }
            other => Some(JsonRpcResponse {
                jsonrpc: "2.0".to_string(),
                id,
                result: None,
                error: Some(JsonRpcError {
                    code: -32601,
                    message: format!("Method not found: {other}"),
                    data: None,
                }),
            }),
        }
    }

    pub async fn call_tool(&self, name: &str, args: serde_json::Value) -> String {
        match name {
            "memory_save" => {
                let content = match args.get("content").and_then(|v| v.as_str()) {
                    Some(c) => c,
                    None => return "[Error] content is required".to_string(),
                };
                let key = args.get("key").and_then(|v| v.as_str());
                let category = args
                    .get("category")
                    .and_then(|v| v.as_str())
                    .unwrap_or("general");
                let importance = args
                    .get("importance")
                    .and_then(|v| v.as_f64())
                    .unwrap_or(0.5);
                let source = args
                    .get("source")
                    .and_then(|v| v.as_str())
                    .unwrap_or("chat");
                let project_id = args.get("project_id").and_then(|v| v.as_str());

                match self
                    .ctx
                    .memory
                    .save_with_project(content, key, category, importance, source, None, project_id)
                    .await
                {
                    Ok(k) => {
                        // Ф40.3: автолинк памяти на символы проекта (OneKE-lite):
                        // упомянутые God Nodes/символы -> meta.code_symbols
                        let mut linked = 0usize;
                        if let Some(pid) = project_id {
                            if let Ok(Some(rec)) = self.ctx.memory.get(&k) {
                                let symbols = self
                                    .ctx
                                    .db
                                    .with_conn(|conn| {
                                        crate::graph::communities::mentioned_symbols(
                                            conn,
                                            pid,
                                            &rec.content,
                                            8,
                                        )
                                    })
                                    .unwrap_or_default();
                                linked = symbols.len();
                                if !symbols.is_empty() {
                                    let mut meta: serde_json::Map<String, serde_json::Value> = rec
                                        .meta
                                        .as_deref()
                                        .and_then(|m| serde_json::from_str(m).ok())
                                        .unwrap_or_default();
                                    meta.insert(
                                        "code_symbols".to_string(),
                                        serde_json::json!(symbols),
                                    );
                                    let meta_str = serde_json::to_string(&meta).unwrap_or_default();
                                    let _ = self.ctx.db.with_conn(|conn| {
                                        conn.execute(
                                            "UPDATE memories SET meta = ?1, updated_at = ?2 WHERE key = ?3",
                                            rusqlite::params![meta_str, chrono::Utc::now().to_rfc3339(), k],
                                        )
                                    });
                                }
                            }
                        }
                        if linked > 0 {
                            format!("saved key={k} (linked code_symbols={linked})")
                        } else {
                            format!("saved key={k}")
                        }
                    }
                    Err(e) => format!("[Error] {e}"),
                }
            }
            "memory_search" => {
                let query = match args.get("query").and_then(|v| v.as_str()) {
                    Some(q) => q,
                    None => return "[Error] query is required".to_string(),
                };
                let limit = args.get("limit").and_then(|v| v.as_u64()).unwrap_or(5) as usize;
                let mode = args
                    .get("mode")
                    .and_then(|v| v.as_str())
                    .unwrap_or("hybrid");

                let hits = match mode {
                    "fts" => {
                        let res = self.ctx.memory.search_fts(query, limit).unwrap_or_default();
                        res.into_iter()
                            .filter_map(|(id, score)| {
                                self.ctx.memory.get_by_id(id).ok().flatten().map(|r| {
                                    crate::memory::MemoryHit {
                                        record: r,
                                        score,
                                        match_type: "fts".to_string(),
                                    }
                                })
                            })
                            .collect::<Vec<_>>()
                    }
                    "vector" => {
                        let res = self
                            .ctx
                            .memory
                            .search_vector(query, limit, 0.0)
                            .await
                            .unwrap_or_default();
                        res.into_iter()
                            .filter_map(|(id, score)| {
                                self.ctx.memory.get_by_id(id).ok().flatten().map(|r| {
                                    crate::memory::MemoryHit {
                                        record: r,
                                        score,
                                        match_type: "vector".to_string(),
                                    }
                                })
                            })
                            .collect::<Vec<_>>()
                    }
                    _ => self
                        .ctx
                        .memory
                        .search_hybrid(query, limit, 0.0)
                        .await
                        .unwrap_or_default(),
                };

                let warming_up = !self.ctx.memory.is_embedder_ready();
                // Issue #2.3: ETA прогрева (фиксация старта/усреднение завершённого).
                let warm_suffix = if warming_up {
                    format!(
                        " ({})",
                        crate::memory::format_warming_suffix(&self.ctx.memory.warmup_eta())
                    )
                } else {
                    self.ctx.memory.warmup_eta();
                    String::new()
                };
                if hits.is_empty() {
                    if warming_up {
                        return format!("ничего не найдено\n[degraded_mode: \"warming_up_embeddings\"{warm_suffix}]");
                    }
                    return "ничего не найдено".to_string();
                }

                let mut out = hits
                    .iter()
                    .enumerate()
                    .map(|(i, h)| {
                        let preview: String = h.record.content.chars().take(200).collect();
                        format!(
                            "[{}] key={} cat={} imp={:.2} score={:.4} | {preview}",
                            i + 1,
                            h.record.key,
                            h.record.category,
                            h.record.importance,
                            h.score
                        )
                    })
                    .collect::<Vec<_>>()
                    .join("\n");

                // Ф23.5: related=true — 1-hop соседи по memory_links отдельным блоком.
                // Ф33.3: mode=graph — PPR-расширение вместо 1-hop (fallback на 1-hop,
                // если PPR недоступен или подграф пуст).
                let want_related = args
                    .get("related")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false)
                    || mode == "graph";
                if want_related {
                    let ids: Vec<i64> = hits.iter().map(|h| h.record.id).collect();
                    let related: Vec<(crate::db::models::MemoryRecord, f64)> = if mode == "graph" {
                        let seeds: Vec<(i64, f64)> =
                            hits.iter().map(|h| (h.record.id, h.score)).collect();
                        match self.ctx.memory.ppr_expand_records(
                            &seeds,
                            5,
                            &self.ctx.settings.ppr_weights,
                            self.ctx.settings.ppr_damping,
                            self.ctx.settings.graph_reason_memory_max_nodes,
                            Some(query),
                        ) {
                            Ok(rows) if !rows.is_empty() => rows,
                            _ => self
                                .ctx
                                .memory
                                .related_records(&ids, 5)
                                .unwrap_or_default()
                                .into_iter()
                                .map(|r| (r, 0.0))
                                .collect(),
                        }
                    } else {
                        self.ctx
                            .memory
                            .related_records(&ids, 5)
                            .unwrap_or_default()
                            .into_iter()
                            .map(|r| (r, 0.0))
                            .collect()
                    };
                    let rel_lines = related
                        .iter()
                        .map(|(r, score)| {
                            let preview: String = r.content.chars().take(120).collect();
                            if *score > 0.0 {
                                format!(
                                    "- key={} cat={} ppr={:.4} | {preview}",
                                    r.key, r.category, score
                                )
                            } else {
                                format!("- key={} cat={} | {preview}", r.key, r.category)
                            }
                        })
                        .collect::<Vec<_>>()
                        .join("\n");
                    if !rel_lines.is_empty() {
                        let label = if mode == "graph" { "ppr" } else { "related" };
                        out = format!("{out}\n[{label}]\n{rel_lines}");
                    }
                }

                // Ф32.2: conflict-разметка — если среди хитов есть пара, связанная
                // kind=contradicts, показать спор целиком с trust обеих сторон.
                {
                    let ids: Vec<i64> = hits.iter().map(|h| h.record.id).collect();
                    if let Ok(conflicts) = self.ctx.memory.conflicts_among(&ids) {
                        let conflict_lines = conflicts
                            .iter()
                            .map(|(ka, ta, kb, tb, ts)| {
                                format!("[conflict] {ka} (trust {ta:.2}) ↔ {kb} (trust {tb:.2}): вердикт дрима {ts}")
                            })
                            .collect::<Vec<_>>()
                            .join("\n");
                        if !conflict_lines.is_empty() {
                            out = format!("{out}\n[conflicts]\n{conflict_lines}");
                        }
                    }
                }
                // Ф25.1: деградация эмбеддингов не молчит
                if crate::embedding::active_backend() == "fake"
                    && self.ctx.settings.embed_provider != "fake"
                {
                    out.push_str(
                        "\n[warn] эмбеддинги деградированы (fallback: fake) — семантический режим недостоверен",
                    );
                } else if warming_up {
                    out.push_str(&format!(
                        "\n[degraded_mode: \"warming_up_embeddings\"{warm_suffix}]"
                    ));
                }
                out
            }
            "memory_update" => {
                let key = match args.get("key").and_then(|v| v.as_str()) {
                    Some(k) => k,
                    None => return "[Error] key is required".to_string(),
                };
                let content = args.get("content").and_then(|v| v.as_str());
                let importance = args.get("importance").and_then(|v| v.as_f64());
                let category = args.get("category").and_then(|v| v.as_str());

                match self
                    .ctx
                    .memory
                    .update(key, content, importance, category)
                    .await
                {
                    Ok(true) => format!("updated key={key}"),
                    Ok(false) => format!("not found key={key}"),
                    Err(e) => format!("[Error] {e}"),
                }
            }
            "memory_forget" => {
                let key = match args.get("key").and_then(|v| v.as_str()) {
                    Some(k) => k,
                    None => return "[Error] key is required".to_string(),
                };
                // Ф68: governance-семантика — причина удаления попадает в audit_log
                let reason = args
                    .get("reason")
                    .and_then(|v| v.as_str())
                    .unwrap_or("не указана");
                match self.ctx.memory.forget(key) {
                    Ok(true) => {
                        self.audit_op(
                            "memory_forget",
                            vec![key.to_string()],
                            serde_json::json!({ "reason": reason }),
                            "memory_forget",
                        );
                        format!("forgotten key={key}")
                    }
                    Ok(false) => format!("not found key={key}"),
                    Err(e) => format!("[Error] {e}"),
                }
            }
            "memory_feedback" => {
                let verdict = match args.get("verdict").and_then(|v| v.as_str()) {
                    Some(v) => v,
                    None => {
                        return "[Error] verdict is required (helpful|unhelpful|outdated)"
                            .to_string()
                    }
                };
                let note = args.get("note").and_then(|v| v.as_str());
                if let Some(node_id) = args.get("node_id").and_then(|v| v.as_str()) {
                    return match crate::graph::telemetry::mute_graph_node(&self.ctx.db, node_id) {
                        Ok(Some(trust_score)) => {
                            self.audit_op(
                                "memory_feedback",
                                vec![node_id.to_string()],
                                serde_json::json!({ "node_id": node_id, "verdict": verdict, "trust_score": trust_score, "note": note }),
                                "memory_feedback",
                            );
                            format!("node muted node_id={node_id} trust_score={trust_score:.3}")
                        }
                        Ok(None) => format!("not found node_id={node_id}"),
                        Err(e) => format!("[Error] {e}"),
                    };
                }
                let key = match args.get("key").and_then(|v| v.as_str()) {
                    Some(k) => k,
                    None => {
                        return "[Error] key is required [Подсказка: key записи памяти из memory_search/memory_save; id уроков (lsn_*) не подходит — feedback только про записи памяти]"
                            .to_string()
                    }
                };
                match self.ctx.memory.record_feedback(key, verdict, note) {
                    Ok(Some(trust)) => {
                        self.audit_op(
                            "memory_feedback",
                            vec![key.to_string()],
                            serde_json::json!({ "verdict": verdict, "trust": trust, "note": note }),
                            "memory_feedback",
                        );
                        format!("feedback recorded key={key} trust={trust:.2}")
                    }
                    Ok(None) => format!("not found key={key}"),
                    Err(e) => format!("[Error] {e}"),
                }
            }
            // 34. memory_merge (Ф31.4): явное подтверждённое слияние
            "memory_merge" => {
                let keys: Vec<String> = args
                    .get("keys")
                    .and_then(|v| v.as_array())
                    .map(|a| {
                        a.iter()
                            .filter_map(|x| x.as_str().map(String::from))
                            .collect()
                    })
                    .unwrap_or_default();
                if keys.len() < 2 {
                    return "[Error] keys: нужно ≥2 ключа для слияния [Подсказка] memory_merge(keys=[\"k-a\",\"k-b\"], canonical_key?, note?)".to_string();
                }
                let canonical = args.get("canonical_key").and_then(|v| v.as_str());
                let note = args.get("note").and_then(|v| v.as_str());
                match self.ctx.memory.merge_records(&keys, canonical, note) {
                    Ok(report) => {
                        self.audit_op(
                            "memory_merge",
                            keys.clone(),
                            serde_json::json!({ "canonical": canonical, "note": note }),
                            "memory_merge",
                        );
                        report
                    }
                    Err(e) => format!("[Error] {e} [Подсказка] проверьте, что ключи живые (не tombstone) — memory_search или memory dedup"),
                }
            }
            "ralph_start" => {
                let (Some(project_id), Some(feature_slug), Some(goal)) = (
                    args.get("project_id").and_then(|v| v.as_str()),
                    args.get("feature_slug").and_then(|v| v.as_str()),
                    args.get("goal").and_then(|v| v.as_str()),
                ) else {
                    return "[Error] project_id, feature_slug, goal are required".to_string();
                };
                match self.ctx.ralph.start(
                    project_id,
                    feature_slug,
                    goal,
                    args.get("autonomy").and_then(|v| v.as_str()),
                    args.get("max_iterations_per_task").and_then(|v| v.as_i64()),
                    args.get("max_total_iterations").and_then(|v| v.as_i64()),
                    args.get("budget_tokens").and_then(|v| v.as_i64()),
                ) {
                    Ok(id) => format!("run_id={id} status=applying"),
                    Err(e) => format!("[Error] {e}"),
                }
            }
            "ralph_iteration" => {
                let (Some(run_id), Some(task_id), Some(n)) = (
                    args.get("run_id").and_then(|v| v.as_str()),
                    args.get("task_id").and_then(|v| v.as_str()),
                    args.get("n").and_then(|v| v.as_i64()),
                ) else {
                    return "[Error] run_id, task_id, n are required".to_string();
                };
                let g = |k: &str| args.get(k).and_then(|v| v.as_str());
                match self.ctx.ralph.iteration(
                    run_id,
                    task_id,
                    n,
                    g("hypothesis"),
                    g("plan"),
                    g("result"),
                    g("tests_summary"),
                    g("ladder_rung"),
                    g("git_before"),
                    g("git_after"),
                    args.get("findings"),
                ) {
                    Ok(o) => format!(
                        "iteration_id={} project={} verdict={} (source={}) ast_changes={} stale_marked={} findings={}",
                        o.iteration_id, o.project_id, o.verdict, o.verdict_source, o.ast_changes, o.stale_marked, o.findings
                    ),
                    Err(e) => format!("[Error] {e}"),
                }
            }
            "ralph_verdict" => {
                let verdict = match args.get("verdict").and_then(|v| v.as_str()) {
                    Some(v) => v,
                    None => return "[Error] verdict is required".to_string(),
                };
                let source = args
                    .get("verdict_source")
                    .and_then(|v| v.as_str())
                    .unwrap_or("manual");
                match self.ctx.ralph.set_verdict(
                    args.get("iteration_id").and_then(|v| v.as_str()),
                    args.get("finding_id").and_then(|v| v.as_str()),
                    verdict,
                    source,
                ) {
                    Ok(msg) => msg,
                    Err(e) => format!("[Error] {e}"),
                }
            }
            "ralph_context" => {
                let (Some(run_id), Some(task_id)) = (
                    args.get("run_id").and_then(|v| v.as_str()),
                    args.get("task_id").and_then(|v| v.as_str()),
                ) else {
                    return "[Error] run_id, task_id are required".to_string();
                };
                let max_tokens = args
                    .get("max_tokens")
                    .and_then(|v| v.as_u64())
                    .unwrap_or(6000) as usize;
                let mode = args.get("mode").and_then(|v| v.as_str()).unwrap_or("full");
                match self.ctx.ralph.context(run_id, task_id, max_tokens, mode) {
                    Ok(block) => block,
                    Err(e) => format!("[Error] {e}"),
                }
            }
            "ralph_report" => {
                match self
                    .ctx
                    .ralph
                    .report(args.get("run_id").and_then(|v| v.as_str()))
                {
                    Ok(report) => report,
                    Err(e) => format!("[Error] {e}"),
                }
            }
            "ast_diff" => {
                let (Some(project_id), Some(from)) = (
                    args.get("project_id").and_then(|v| v.as_str()),
                    args.get("from").and_then(|v| v.as_str()),
                ) else {
                    return "[Error] project_id, from are required".to_string();
                };
                match self.ctx.ralph.ast_diff(
                    project_id,
                    from,
                    args.get("to").and_then(|v| v.as_str()),
                ) {
                    Ok(diff) => diff,
                    Err(e) => format!("[Error] {e}"),
                }
            }
            "ast_history" => {
                let (Some(project_id), Some(symbol)) = (
                    args.get("project_id").and_then(|v| v.as_str()),
                    args.get("symbol").and_then(|v| v.as_str()),
                ) else {
                    return "[Error] project_id, symbol are required".to_string();
                };
                match self.ctx.ralph.ast_history(project_id, symbol) {
                    Ok(history) => history,
                    Err(e) => format!("[Error] {e}"),
                }
            }
            "memory_context" => {
                let query = args.get("query").and_then(|v| v.as_str());
                let limit = args
                    .get("max_tokens")
                    .and_then(|v| v.as_u64())
                    .unwrap_or(30) as usize;
                // max_chars (Фаза 22): агент может сузить бюджет; по умолчанию — настройка.
                let max_chars = args
                    .get("max_chars")
                    .and_then(|v| v.as_u64())
                    .map(|v| v as usize)
                    .or(Some(self.ctx.settings.prefetch_max_chars));
                // author (Ф25.2): записи с чужим meta.author исключаются из блока
                let author = args
                    .get("author")
                    .and_then(|v| v.as_str())
                    .filter(|s| !s.is_empty())
                    .map(String::from);
                // Ф65.3: проект pinned-слотов — явный project_id или активный проект сессии
                let project = args
                    .get("project_id")
                    .and_then(|v| v.as_str())
                    .filter(|s| !s.is_empty())
                    .map(String::from)
                    .or_else(|| {
                        self.ctx
                            .active_project_id
                            .try_read()
                            .ok()
                            .and_then(|g| g.clone())
                    });
                let post_compact = args
                    .get("post_compact")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false);
                // При post_compact=true дефолтный бюджет — 2048 символов (если max_chars не задан явно)
                let effective_max_chars = if post_compact && args.get("max_chars").is_none() {
                    Some(2048)
                } else {
                    max_chars
                };
                let opts = crate::memory::ContextOptions {
                    max_chars: effective_max_chars,
                    half_life_days: self.ctx.settings.recency_half_life_days,
                    author,
                    trust_weight: self.ctx.settings.context_trust_weight,
                    project,
                    post_compact,
                    ..Default::default()
                };
                match self.ctx.memory.build_context(limit, query, &opts).await {
                    Ok(mut ctx) => {
                        if !post_compact && limit >= 256 {
                            if let (Some(q), Some(pid)) = (query, opts.project.as_deref()) {
                                let total_budget = limit.saturating_mul(crate::graph::repomap::TOKEN_CHARS);
                                let used = ctx.len();
                                let rem_tokens = total_budget.saturating_sub(used)
                                    / crate::graph::repomap::TOKEN_CHARS;
                                if rem_tokens >= 32 {
                                    if let Ok(hits) = self
                                        .ctx
                                        .graph
                                        .ppr_search(
                                            q,
                                            Some(pid),
                                            32,
                                            self.ctx.settings.ppr_damping,
                                            &self.ctx.settings.ppr_weights,
                                        )
                                        .await
                                    {
                                        let skel_nodes: Vec<crate::graph::repomap::SkeletonNode> = hits
                                            .iter()
                                            .map(|h| crate::graph::repomap::SkeletonNode {
                                                node_id: h.node_id,
                                                label: h.label.clone(),
                                                node_type: h.node_type.clone(),
                                                score: h.score,
                                            })
                                            .collect();
                                        let conn_arc = self.ctx.db.conn_arc();
                                        if let Ok(conn) = conn_arc.lock() {
                                            if let Ok(skel) = crate::graph::repomap::render_ast_skeleton_with_cfg(
                                                &conn,
                                                Some(pid),
                                                &skel_nodes,
                                                rem_tokens,
                                                self.ctx.settings.ppr_config.elbow_ratio,
                                                self.ctx.settings.ppr_config.elbow_drop_ratio,
                                            ) {
                                                if !skel.is_empty() {
                                                    ctx.push_str(&format!("\n<ast_skeleton>\n{skel}\n</ast_skeleton>"));
                                                }
                                            }
                                        };
                                    }
                                }
                            }
                        }
                        let _ = self.ctx.telemetry.maybe_flush(&self.ctx.db);
                        ctx
                    }
                    Err(e) => format!("[Error] {e}"),
                }
            }
            "workspace_read" => {
                let file = match args.get("file").and_then(|v| v.as_str()) {
                    Some(f) => f,
                    None => return "[Error] file is required".to_string(),
                };
                match self.ctx.workspace.read_file(file) {
                    Ok(content) => content,
                    Err(e) => format!("[Error] {e}"),
                }
            }
            "workspace_write" => {
                let file = match args.get("file").and_then(|v| v.as_str()) {
                    Some(f) => f,
                    None => return "[Error] file is required".to_string(),
                };
                let content = match args.get("content").and_then(|v| v.as_str()) {
                    Some(c) => c,
                    None => return "[Error] content is required".to_string(),
                };
                let msg = args
                    .get("commit_message")
                    .and_then(|v| v.as_str())
                    .unwrap_or("");

                match self.ctx.workspace.write_file(file, content) {
                    Ok(_) => {
                        // Ф68: аудит записи воркспейса — имя файла и размер, контент не пишется
                        self.audit_op(
                            "workspace_write",
                            vec![file.to_string()],
                            serde_json::json!({ "bytes": content.len(), "commit_message": msg }),
                            "workspace_write",
                        );
                        let commit_msg = if msg.is_empty() {
                            format!("agent write: {file}")
                        } else {
                            msg.to_string()
                        };
                        let sha = self.ctx.gitstore.auto_commit(&commit_msg);
                        format!(
                            "written {file}{}",
                            sha.map(|s| format!(" commit={s}")).unwrap_or_default()
                        )
                    }
                    Err(e) => format!("[Error] {e}"),
                }
            }
            "session_log" => {
                let user_text = match args.get("user_text").and_then(|v| v.as_str()) {
                    Some(u) => u,
                    None => return "[Error] user_text is required".to_string(),
                };
                let assistant_text = match args.get("assistant_text").and_then(|v| v.as_str()) {
                    Some(a) => a,
                    None => return "[Error] assistant_text is required".to_string(),
                };
                // Ф69.1: скрабинг секретов перед записью в daily-лог и pending-сессию
                let user_text = crate::lifecycle::redact::redact_for_capture(&self.ctx.db, user_text);
                let assistant_text =
                    crate::lifecycle::redact::redact_for_capture(&self.ctx.db, assistant_text);
                let source = args
                    .get("source")
                    .and_then(|v| v.as_str())
                    .unwrap_or("hermes");
                // Ф25.2: автор хода (turn_author) — в meta записи daily-лога
                let mut meta = serde_json::json!({ "source": source });
                if let Some(a) = args
                    .get("author")
                    .and_then(|v| v.as_str())
                    .filter(|s| !s.is_empty())
                {
                    meta["author"] = serde_json::Value::String(a.to_string());
                }

                let _ = self
                    .ctx
                    .workspace
                    .log_daily_session(&user_text, &assistant_text, Some(meta));

                let mut session = self.ctx.pending_session.lock().await;
                session.append("user", &user_text);
                session.append("assistant", &assistant_text);

                match self.ctx.consolidator.maybe_consolidate(&mut session).await {
                    Ok(res) if res.consolidated => format!("logged +consolidated x{}", res.entries),
                    Ok(_) => "logged".to_string(),
                    Err(e) => format!("[Error] {e}"),
                }
            }
            "session_ingest" => {
                let messages = match args.get("messages").and_then(|v| v.as_array()) {
                    Some(m) if !m.is_empty() => m,
                    _ => {
                        return "[Error] messages is required (непустой массив {role, content})"
                            .to_string()
                    }
                };
                let source = args
                    .get("source")
                    .and_then(|v| v.as_str())
                    .unwrap_or("hermes");
                let session_id = args
                    .get("session_id")
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
                // Ф25.2: автор хода — в meta записей daily-лога
                let mut entry_meta =
                    serde_json::json!({ "source": source, "session_id": session_id });
                if let Some(a) = args
                    .get("author")
                    .and_then(|v| v.as_str())
                    .filter(|s| !s.is_empty())
                {
                    entry_meta["author"] = serde_json::Value::String(a.to_string());
                }

                // Дедуп: kv "ingest:<session_id>" хранит, сколько сообщений этой сессии
                // уже принято (включая пропущенные роли) — повторный вызов с полной
                // транскриптой добавляет только хвост.
                let kv_key = format!("ingest:{session_id}");
                let already: usize = if session_id.is_empty() {
                    0
                } else {
                    self.ctx
                        .db
                        .get_kv(&kv_key)
                        .ok()
                        .flatten()
                        .and_then(|v| v.parse().ok())
                        .unwrap_or(0)
                };

                let mut skipped = 0usize;
                let mut new_pairs: Vec<(String, String)> = Vec::new();
                let mut pending_user = String::new();
                let mut has_user = false;
                for (i, m) in messages.iter().enumerate() {
                    if i < already {
                        skipped += 1;
                        continue;
                    }
                    let role = m.get("role").and_then(|v| v.as_str()).unwrap_or("");
                    let content = m.get("content").and_then(|v| v.as_str()).unwrap_or("");
                    if role != "user" && role != "assistant" {
                        continue;
                    }
                    // Ф69.1: скрабинг секретов перед записью в daily-лог
                    let content =
                        crate::lifecycle::redact::redact_for_capture(&self.ctx.db, content);
                    let content = content.as_str();
                    if role == "user" {
                        if has_user {
                            pending_user.push('\n');
                        }
                        pending_user.push_str(content);
                        has_user = true;
                    } else {
                        let user_text = if has_user {
                            pending_user.clone()
                        } else {
                            String::new()
                        };
                        new_pairs.push((user_text, content.to_string()));
                        pending_user.clear();
                        has_user = false;
                    }
                }
                // Хвостовой user без ответа не пишем — пара ещё не завершилась.

                if new_pairs.is_empty() {
                    if !session_id.is_empty() {
                        let _ = self.ctx.db.set_kv(&kv_key, &messages.len().to_string());
                    }
                    return format!(
                        "ingested pairs=0 skipped_msgs={skipped} (новых сообщений нет)"
                    );
                }

                let mut written = 0usize;
                let mut consolidated = 0usize;
                let mut last_err: Option<String> = None;
                {
                    let mut session = self.ctx.pending_session.lock().await;
                    for (u, a) in &new_pairs {
                        let _ =
                            self.ctx
                                .workspace
                                .log_daily_session(u, a, Some(entry_meta.clone()));
                        session.append("user", u);
                        session.append("assistant", a);
                        written += 1;
                        match self.ctx.consolidator.maybe_consolidate(&mut session).await {
                            Ok(res) if res.consolidated => consolidated += res.entries,
                            Ok(_) => {}
                            Err(e) => {
                                tracing::warn!("session_ingest: консолидация не удалась: {e}");
                                last_err = Some(e.to_string());
                            }
                        }
                    }
                }

                if !session_id.is_empty() {
                    let consumed = already.max(messages.len());
                    if let Err(e) = self.ctx.db.set_kv(&kv_key, &consumed.to_string()) {
                        tracing::warn!("session_ingest: не сохранить дедуп-счётчик: {e}");
                    }
                }

                let mut out = format!("ingested pairs={written} skipped_msgs={skipped}");
                if consolidated > 0 {
                    out.push_str(&format!(" +consolidated x{consolidated}"));
                }
                if let Some(e) = last_err {
                    out.push_str(&format!(" [Error] консолидация: {e}"));
                }
                out
            }
            "knowledge_extract" => {
                let text_arg = args.get("text").and_then(|v| v.as_str());
                let file_path = args.get("file_path").and_then(|v| v.as_str());
                let max_chunks = args
                    .get("max_chunks")
                    .and_then(|v| v.as_u64())
                    .unwrap_or(200) as usize;

                let (text, title, meta) = if let Some(path) = file_path {
                    match read_document(path) {
                        Ok((t, m)) => {
                            let title = m.file_name.clone();
                            let meta_json = serde_json::to_string(&m).unwrap_or_default();
                            (t, title, meta_json)
                        }
                        Err(e) => return format!("[Error] {e}"),
                    }
                } else if let Some(t) = text_arg {
                    (t.to_string(), "текст из чата".to_string(), "{}".to_string())
                } else {
                    return "[Error] укажите text или file_path".to_string();
                };

                if text.trim().is_empty() {
                    return "[Error] пустой текст".to_string();
                }

                let now = utcnow();
                let doc_id: i64 = match self.ctx.db.with_conn(|conn| {
                    conn.execute(
                        "INSERT INTO documents (title, path, meta, created_at) VALUES (?1, ?2, ?3, ?4)",
                        rusqlite::params![title, file_path, meta, now],
                    )?;
                    Ok(conn.last_insert_rowid())
                }) {
                    Ok(id) => id,
                    Err(e) => return format!("[Error] {e}"),
                };

                let chunks = split_into_chunks(&text, 3000, 300);
                let limited_chunks: Vec<String> = chunks.into_iter().take(max_chunks).collect();
                let chunk_vecs = self
                    .ctx
                    .embedder
                    .embed(&limited_chunks)
                    .await
                    .unwrap_or_default();

                let _ = self.ctx.db.with_conn(|conn| {
                    for (ord, (chunk, vec)) in limited_chunks.iter().zip(chunk_vecs.iter()).enumerate() {
                        let blob = serialize_q(vec);
                        let _ = conn.execute(
                            "INSERT INTO chunks (doc_id, ordinal, text, embedding, created_at) VALUES (?1, ?2, ?3, ?4, ?5)",
                            rusqlite::params![doc_id, ord as i64, chunk, blob, now],
                        );
                    }
                    Ok(())
                });

                let extractor = Extractor::new(self.ctx.llm.clone(), max_chunks);
                match extractor.extract(&text).await {
                    Ok(result) => {
                        let (new_nodes, updated_nodes, new_edges) = self
                            .ctx
                            .graph
                            .upsert_extraction(&result)
                            .await
                            .unwrap_or_default();
                        let mut out = format!(
                            "doc_id={doc_id} chunks={}(+{} пропущено) entities={}новых+{}дублей relations={}новых",
                            result.chunks_processed, result.chunks_skipped, new_nodes, updated_nodes, new_edges
                        );
                        // Упавшие LLM-вызовы не тихие: entities=0 должен объясняться.
                        if result.llm_failed > 0 {
                            let err = result.last_error.unwrap_or_default();
                            out.push_str(&format!(
                                "\n[Error] LLM-экстракция не удалась для {}/{} чанков: {err}\n\
                                 [Подсказка] Чанки проиндексированы без графа. Проверьте OB2H_LLM_API_KEY \
                                 (имя env-переменной с ключом или сам ключ) и OB2H_LLM_BASE_URL, \
                                 затем повторите knowledge_extract.",
                                result.llm_failed, result.chunks_processed
                            ));
                        }
                        out
                    }
                    Err(e) => format!("[Error] {e}"),
                }
            }
            "graph_search" => {
                let query = match args.get("query").and_then(|v| v.as_str()) {
                    Some(q) => q,
                    None => return "[Error] query is required".to_string(),
                };
                let limit = args.get("limit").and_then(|v| v.as_u64()).unwrap_or(10) as usize;
                let mode = args
                    .get("mode")
                    .and_then(|v| v.as_str())
                    .unwrap_or("classic");

                // Ф29.2: mode=ppr — PPR-ранжирование графа знаний (multi-hop поверх сидов).
                if mode == "ppr" {
                    let pid = match args
                        .get("project_id")
                        .and_then(|v| v.as_str())
                        .map(String::from)
                    {
                        Some(p) => Some(p),
                        None => self.ctx.active_project_id.read().await.clone(),
                    };
                    let Some(pid) = pid else {
                        return "[Error] mode=ppr требует project_id или активный проект сессии"
                            .to_string();
                    };
                    match self
                        .ctx
                        .graph
                        .ppr_search(
                            query,
                            Some(&pid),
                            limit,
                            self.ctx.settings.ppr_damping,
                            &self.ctx.settings.ppr_weights,
                        )
                        .await
                    {
                        Ok(hits) if hits.is_empty() => return "граф пуст по запросу".to_string(),
                        Ok(hits) => {
                            let mut lines = vec![format!("узлов (ppr): {}", hits.len())];
                            for h in &hits {
                                lines.push(format!(
                                    "- {} ({}, val={}) ppr={:.4}{}",
                                    h.label,
                                    h.node_type,
                                    h.val,
                                    h.score,
                                    h.file_path
                                        .as_deref()
                                        .map(|p| format!(" — {p}"))
                                        .unwrap_or_default()
                                ));
                            }
                            return lines.join("\n");
                        }
                        Err(e) => return format!("[Error] {e}"),
                    }
                }

                match self.ctx.graph.search(query, limit, true).await {
                    Ok(found) => {
                        if found.nodes.is_empty() {
                            return "граф пуст по запросу".to_string();
                        }
                        let mut lines = vec![format!(
                            "узлов: {}, связей: {}",
                            found.nodes.len(),
                            found.edges.len()
                        )];
                        for n in found.nodes.iter().take(limit) {
                            let desc = n
                                .description
                                .as_deref()
                                .map(|d| format!(" — {d}"))
                                .unwrap_or_default();
                            lines.push(format!(
                                "- {} ({}, val={}){}",
                                n.label, n.node_type, n.val, desc
                            ));
                        }
                        for e in found.edges.iter().take(limit * 2) {
                            lines.push(format!(
                                "- {} --[{}]--> {}",
                                e.source_label, e.label, e.target_label
                            ));
                        }
                        lines.join("\n")
                    }
                    Err(e) => format!("[Error] {e}"),
                }
            }
            "graph_reason" => {
                let query = match args.get("query").and_then(|v| v.as_str()) {
                    Some(q) => q,
                    None => return "[Error] query is required".to_string(),
                };
                // Ф33.2: scope=docs|memory|all. Отсутствие scope — прежнее поведение
                // (граф знаний), регресс-тест контракта сохранён; scope=memory —
                // PPR-подграф по памяти, scope=all — граф знаний + память.
                let scope = args.get("scope").and_then(|v| v.as_str()).unwrap_or("docs");
                let mut memory_block = String::new();
                if scope == "memory" || scope == "all" {
                    if let Ok(pc) = self
                        .ctx
                        .memory
                        .ppr_context(
                            query,
                            8,
                            &self.ctx.settings.ppr_weights,
                            self.ctx.settings.ppr_damping,
                            self.ctx.settings.graph_reason_memory_max_nodes,
                            self.ctx.settings.graph_reason_memory_timeout_ms,
                        )
                        .await
                    {
                        if !pc.records.is_empty() {
                            let mem_ids: Vec<i64> = pc.records.iter().map(|r| r.0.id).collect();
                            self.ctx.telemetry.record_memory_hits(&mem_ids);
                            let _ = self.ctx.telemetry.maybe_flush(&self.ctx.db);
                            memory_block = format!(
                                "memory_confidence: {:.3}\nmemory_nodes: {} (truncated={}, {} ms)\n{}",
                                pc.confidence,
                                pc.nodes,
                                pc.truncated,
                                pc.elapsed_ms,
                                pc.facts.join("\n")
                            );
                        }
                    }
                }
                if scope == "memory" {
                    return if memory_block.is_empty() {
                        "В памяти нет данных по запросу.".to_string()
                    } else {
                        format!("scope: memory\n{memory_block}")
                    };
                }

                match self.ctx.graph.reason(query, self.ctx.llm.clone()).await {
                    Ok(res) => {
                        let steps = res.reasoning_steps.join("; ");
                        let entities = res.used_entities.join(", ");
                        // Ф29.3 + 73.8: scope=all или max_tokens дополняет факт-блок PPR-подграфом / AST-скелетом
                        let max_tokens = args
                            .get("max_tokens")
                            .and_then(|v| v.as_u64())
                            .map(|v| v as usize);
                        let req_pid = args
                            .get("project_id")
                            .and_then(|v| v.as_str())
                            .filter(|s| !s.is_empty())
                            .map(String::from);
                        let mut ppr_docs = String::new();
                        if scope == "all" || max_tokens.is_some() {
                            let pid = match req_pid {
                                Some(p) => Some(p),
                                None => self.ctx.active_project_id.read().await.clone(),
                            };
                            if let Some(pid) = pid {
                                let top_k = if max_tokens.is_some() { 32 } else { 5 };
                                if let Ok(hits) = self
                                    .ctx
                                    .graph
                                    .ppr_search(
                                        query,
                                        Some(&pid),
                                        top_k,
                                        self.ctx.settings.ppr_damping,
                                        &self.ctx.settings.ppr_weights,
                                    )
                                    .await
                                {
                                    let hit_ids: Vec<i64> = hits.iter().map(|h| h.node_id).collect();
                                    self.ctx.telemetry.record_graph_hits(&hit_ids);
                                    let _ = self.ctx.telemetry.maybe_flush(&self.ctx.db);
                                    if let Some(mt) = max_tokens {
                                        let skel_nodes: Vec<crate::graph::repomap::SkeletonNode> = hits
                                            .iter()
                                            .map(|h| crate::graph::repomap::SkeletonNode {
                                                node_id: h.node_id,
                                                label: h.label.clone(),
                                                node_type: h.node_type.clone(),
                                                score: h.score,
                                            })
                                            .collect();
                                        let conn_arc = self.ctx.db.conn_arc();
                                        if let Ok(conn) = conn_arc.lock() {
                                            if let Ok(skel) = crate::graph::repomap::render_ast_skeleton_with_cfg(
                                                &conn,
                                                Some(&pid),
                                                &skel_nodes,
                                                mt,
                                                self.ctx.settings.ppr_config.elbow_ratio,
                                                self.ctx.settings.ppr_config.elbow_drop_ratio,
                                            ) {
                                                if !skel.is_empty() {
                                                    ppr_docs = format!("\nast_skeleton:\n{skel}");
                                                }
                                            }
                                        };
                                    } else {
                                        let lines: Vec<String> = hits
                                            .iter()
                                            .map(|h| {
                                                format!(
                                                    "- {} ({}) ppr={:.4}",
                                                    h.label, h.node_type, h.score
                                                )
                                            })
                                            .collect();
                                        if !lines.is_empty() {
                                            ppr_docs = format!("\nppr_docs:\n{}", lines.join("\n"));
                                        }
                                    }
                                }
                            }
                        }
                        format!(
                            "answer: {}\nconfidence: {}\nentities: {}\nsteps: {}{}{}",
                            res.answer,
                            res.confidence,
                            if entities.is_empty() { "-" } else { &entities },
                            if steps.is_empty() { "-" } else { &steps },
                            if memory_block.is_empty() {
                                String::new()
                            } else {
                                format!("\nscope: all\n{memory_block}")
                            },
                            ppr_docs
                        )
                    }
                    Err(e) => format!("[Error] {e}"),
                }
            }
            "graph_stats" => match self.ctx.graph.stats() {
                Ok(s) => format!(
                    "nodes={} edges={} documents={} chunks={}",
                    s.nodes, s.edges, s.documents, s.chunks
                ),
                Err(e) => format!("[Error] {e}"),
            },
            "dream_run" => {
                let background = args
                    .get("background")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false);
                let lock = self.ctx.dream_lock.clone();

                if background {
                    let dream = self.ctx.dream.clone();
                    tokio::spawn(async move {
                        let _guard = lock.lock().await;
                        let _ = dream.run("manual-bg").await;
                    });
                    "дрим запущен в фоне — статус: dream_status".to_string()
                } else {
                    let _guard = lock.lock().await;
                    match self.ctx.dream.run("manual").await {
                        Ok(res) => {
                            if res.status == "error" {
                                format!("[Error] {}", res.error.unwrap_or_default())
                            } else {
                                format!(
                                    "run_id={} processed={} edits={} commit={}{}",
                                    res.run_id,
                                    res.processed,
                                    res.edits,
                                    res.commit.unwrap_or_else(|| "-".to_string()),
                                    res.note.map(|n| format!(" ({n})")).unwrap_or_default()
                                )
                            }
                        }
                        Err(e) => format!("[Error] {e}"),
                    }
                }
            }
            "dream_status" => match self.ctx.dream.last_status() {
                Ok(Some(status)) => serde_json::to_string_pretty(&status).unwrap_or_default(),
                Ok(None) => "last_run: никогда\ndream_cursor: none".to_string(),
                Err(e) => format!("[Error] {e}"),
            },
            "dream_log" => {
                let limit = args.get("limit").and_then(|v| v.as_u64()).unwrap_or(10) as usize;
                let entries = self.ctx.gitstore.log(limit);
                if entries.is_empty() {
                    return "коммитов нет".to_string();
                }
                entries
                    .into_iter()
                    .map(|e| format!("{} {} {}", e.sha, e.date, e.message))
                    .collect::<Vec<_>>()
                    .join("\n")
            }
            "dream_restore" => {
                let commit = match args.get("commit").and_then(|v| v.as_str()) {
                    Some(c) => c,
                    None => return "[Error] commit is required".to_string(),
                };
                self.ctx.gitstore.restore(commit)
            }
            "omnes_stats" => {
                let db_size = self
                    .ctx
                    .settings
                    .db_path()
                    .metadata()
                    .map(|m| m.len())
                    .unwrap_or(0);
                // Ф25.1: активный бэкенд эмбеддингов (деградация видна в stats)
                let backend = crate::embedding::active_backend();
                let counts = self
                    .ctx
                    .db
                    .with_conn(|conn| {
                        let m: i64 = conn
                            .query_row("SELECT count(*) FROM memories", [], |r| r.get(0))
                            .unwrap_or(0);
                        let r: i64 = conn
                            .query_row("SELECT count(*) FROM memory_relations", [], |r| r.get(0))
                            .unwrap_or(0);
                        let d: i64 = conn
                            .query_row("SELECT count(*) FROM documents", [], |r| r.get(0))
                            .unwrap_or(0);
                        let c: i64 = conn
                            .query_row("SELECT count(*) FROM chunks", [], |r| r.get(0))
                            .unwrap_or(0);
                        let gn: i64 = conn
                            .query_row("SELECT count(*) FROM graph_nodes", [], |r| r.get(0))
                            .unwrap_or(0);
                        let ge: i64 = conn
                            .query_row("SELECT count(*) FROM graph_edges", [], |r| r.get(0))
                            .unwrap_or(0);
                        let dr: i64 = conn
                            .query_row("SELECT count(*) FROM dream_runs", [], |r| r.get(0))
                            .unwrap_or(0);
                        // Ф28.3: блок Ralph
                        let rr: i64 = conn
                            .query_row("SELECT count(*) FROM ralph_runs", [], |r| r.get(0))
                            .unwrap_or(0);
                        let ri: i64 = conn
                            .query_row("SELECT count(*) FROM ralph_iterations", [], |r| r.get(0))
                            .unwrap_or(0);
                        let rf: i64 = conn
                            .query_row("SELECT count(*) FROM ralph_findings", [], |r| r.get(0))
                            .unwrap_or(0);
                        let sec: i64 = conn
                            .query_row("SELECT count(*) FROM secrets", [], |r| r.get(0))
                            .unwrap_or(0);
                        Ok((m, r, d, c, gn, ge, dr, rr, ri, rf, sec))
                    })
                    .unwrap_or_default();

                let metrics = crate::graph::telemetry::stage_metrics::snapshot_summary();
                format!(
                    "memories={} relations={} documents={} chunks={} graph_nodes={} graph_edges={} dream_runs={} db={}KB backend={} ralph: runs={} iters={} findings={} secrets: records={} metrics=[{}]",
                    counts.0, counts.1, counts.2, counts.3, counts.4, counts.5, counts.6, db_size / 1024, backend,
                    counts.7, counts.8, counts.9, counts.10, metrics
                )
            }
            "omnes_backup" => match self.ctx.backup.create() {
                Ok(path) => format!("backup: {}", path.display()),
                Err(e) => format!("[Error] {e}"),
            },
            "project_init" => {
                let id = match args.get("id").and_then(|v| v.as_str()) {
                    Some(i) => i,
                    None => return "[Error] id is required".to_string(),
                };
                let name = match args.get("name").and_then(|v| v.as_str()) {
                    Some(n) => n,
                    None => return "[Error] name is required".to_string(),
                };
                let path = match args.get("path").and_then(|v| v.as_str()) {
                    Some(p) => p,
                    None => return "[Error] path is required".to_string(),
                };
                let desc = args.get("description").and_then(|v| v.as_str());
                let tech_stack: Option<Vec<String>> = args.get("tech_stack").and_then(|v| {
                    v.as_array().map(|arr| {
                        arr.iter()
                            .filter_map(|x| x.as_str().map(|s| s.to_string()))
                            .collect()
                    })
                });

                match self
                    .ctx
                    .project
                    .register_project(id, name, path, desc, tech_stack.as_deref())
                {
                    Ok(p) => format!(
                        "project registered: id={} name='{}' root='{}'",
                        p.id, p.name, p.root_path
                    ),
                    Err(e) => format!("[Error] {e}"),
                }
            }
            // Фаза MCP-only AST: скан уходит в фон и не упирается в таймаут
            // MCP-клиента (~60 c); по умолчанию ждём до 45 c и отдаём результат,
            // иначе — статус и указание поллить project_scan_status.
            "project_scan" => {
                let id = match args.get("id").and_then(|v| v.as_str()) {
                    Some(i) => i,
                    None => return "[Error] id is required".to_string(),
                };
                let path = args.get("path").and_then(|v| v.as_str());
                let incremental = args
                    .get("incremental")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(true);
                let wait = args.get("wait").and_then(|v| v.as_bool()).unwrap_or(true);

                let job = match self.ctx.scan_jobs.start(id, path, incremental) {
                    Ok(j) => j,
                    Err(e) => return format!("[Error] {e}"),
                };
                if !wait {
                    return format!(
                        "scan of '{}' started in background at {}; poll project_scan_status id={}",
                        id, job.started_at, id
                    );
                }

                match self
                    .ctx
                    .scan_jobs
                    .wait_for(id, std::time::Duration::from_secs(45))
                    .await
                {
                    Some(job) => match job.status {
                        crate::project::ScanJobStatus::Done(r) => format!(
                            "project '{}' scanned: files={} nodes={} edges={} total_lines={} embedded={}",
                            id, r.files_scanned, r.nodes, r.edges, r.lines_total, r.embedded
                        ),
                        crate::project::ScanJobStatus::Failed(e) => format!("[Error] {e}"),
                        crate::project::ScanJobStatus::Running => format!(
                            "scan of '{}' still running (started at {}); poll project_scan_status id='{}'",
                            id, job.started_at, id
                        ),
                    },
                    None => "[Error] scan job not found".to_string(),
                }
            }
            "project_scan_status" => {
                let id = match args.get("id").and_then(|v| v.as_str()) {
                    Some(i) => i,
                    None => return "[Error] id is required".to_string(),
                };
                let stats = match self.ctx.project.get_project_stats(id) {
                    Ok(s) => s,
                    Err(e) => return format!("[Error] {e}"),
                };
                let pending = self.ctx.project.pending_embeddings(id).unwrap_or(0);

                let job_line = match self.ctx.scan_jobs.job(id) {
                    Some(job) => match &job.status {
                        crate::project::ScanJobStatus::Running => {
                            format!("job: running (started at {})", job.started_at)
                        }
                        crate::project::ScanJobStatus::Done(r) => format!(
                            "job: done ({} → {}): files={} nodes={} edges={} lines={} embedded={}",
                            job.started_at,
                            job.finished_at.as_deref().unwrap_or("?"),
                            r.files_scanned,
                            r.nodes,
                            r.edges,
                            r.lines_total,
                            r.embedded
                        ),
                        crate::project::ScanJobStatus::Failed(e) => {
                            format!("job: failed ({}): {e}", job.started_at)
                        }
                    },
                    None => "job: none in this server session".to_string(),
                };

                format!(
                    "project '{}' ({}) root={}\n{}\ndb: ast_nodes={} edges={} god_nodes={} pending_embedding={} last_scanned={}",
                    id,
                    stats.name,
                    stats.root_path,
                    job_line,
                    stats.ast_nodes,
                    stats.total_edges,
                    stats.god_nodes,
                    pending,
                    stats.last_scanned_at.as_deref().unwrap_or("никогда")
                )
            }
            "project_context" => {
                let id = match args.get("id").and_then(|v| v.as_str()) {
                    Some(i) => i,
                    None => return "[Error] id is required".to_string(),
                };
                let query = args.get("query").and_then(|v| v.as_str());
                let mode = args
                    .get("mode")
                    .and_then(|v| v.as_str())
                    .unwrap_or("context");

                // Ф37: repo_map — компактная карта «файл → символы» под token budget
                if mode == "repo_map" {
                    let max_tokens = args
                        .get("max_tokens")
                        .and_then(|v| v.as_u64())
                        .unwrap_or(4096) as usize;
                    let with_memory = args
                        .get("with_memory")
                        .and_then(|v| v.as_bool())
                        .unwrap_or(false);
                    return match self.ctx.db.with_conn(|conn| {
                        crate::graph::repomap::build_repo_map(
                            conn,
                            id,
                            query,
                            max_tokens,
                            with_memory,
                        )
                    }) {
                        Ok(m) => m,
                        Err(e) => format!("[Error] {e}"),
                    };
                }

                match self.ctx.db.with_conn(|conn| {
                    crate::graph::GraphAnalytics::build_project_context(conn, id, query)
                }) {
                    Ok(ctx) => ctx,
                    Err(e) => format!("[Error] {e}"),
                }
            }
            "project_graph_search" => {
                let id = match args.get("id").and_then(|v| v.as_str()) {
                    Some(i) => i,
                    None => return "[Error] id is required".to_string(),
                };
                let query = match args.get("query").and_then(|v| v.as_str()) {
                    Some(q) => q,
                    None => return "[Error] query is required".to_string(),
                };
                let limit = args.get("limit").and_then(|v| v.as_u64()).unwrap_or(15) as usize;
                let provenance = args
                    .get("provenance")
                    .and_then(|v| v.as_str())
                    .unwrap_or("all");
                let mode = args
                    .get("mode")
                    .and_then(|v| v.as_str())
                    .unwrap_or("hybrid");

                // Ф36.2: структурные режимы — callers/callees по query-символу
                if mode == "callers" || mode == "callees" {
                    let dir = if mode == "callers" {
                        crate::graph::callpath::Dir::Callers
                    } else {
                        crate::graph::callpath::Dir::Callees
                    };
                    let depth = args.get("depth").and_then(|v| v.as_u64()).unwrap_or(2) as usize;
                    return match self.ctx.db.with_conn(|conn| {
                        let Some(sym) = crate::graph::callpath::resolve_symbol(conn, id, query)?
                        else {
                            return Ok(format!("[callers/callees] символ не найден: {query}"));
                        };
                        let links =
                            crate::graph::callpath::neighbors(conn, id, sym.id, dir, depth, limit)?;
                        let header = format!(
                            "{} `{}` ({})",
                            if dir == crate::graph::callpath::Dir::Callers {
                                "Callers"
                            } else {
                                "Callees"
                            },
                            sym.label,
                            sym.location()
                        );
                        Ok(crate::graph::callpath::format_links(&header, &links))
                    }) {
                        Ok(text) => text,
                        Err(e) => format!("[Error] {e}"),
                    };
                }

                match self
                    .ctx
                    .graph
                    .search_project_nodes_hybrid(id, query, mode, provenance, limit)
                    .await
                {
                    Ok(nodes) => {
                        if nodes.is_empty() {
                            "совпадений в графе проекта не найдено".to_string()
                        } else {
                            let mut lines = Vec::new();
                            for n in nodes {
                                let loc = if let (Some(f), Some(l)) = (&n.file_path, n.line_start) {
                                    format!("{}:{}", f, l)
                                } else {
                                    "-".to_string()
                                };
                                let god_mark = if n.is_god_node { " [👑 GodNode]" } else { "" };
                                lines.push(format!(
                                    "- `{}` [{}] ({}) score={:.4} prov={}{}: {}",
                                    n.label,
                                    n.node_type,
                                    loc,
                                    n.score,
                                    n.provenance.as_deref().unwrap_or("ast"),
                                    god_mark,
                                    n.description.as_deref().unwrap_or("")
                                ));
                            }
                            lines.join("\n")
                        }
                    }
                    Err(e) => format!("[Error] {e}"),
                }
            }
            "project_call_path" => {
                // Ф36.1: структурные запросы — путь from→to или callers/callees
                let from_symbol = match args.get("from_symbol").and_then(|v| v.as_str()) {
                    Some(s) => s,
                    None => return "[Error] from_symbol is required".to_string(),
                };
                let active_proj = self.ctx.active_project_id.read().await.clone();
                let id = match args
                    .get("id")
                    .and_then(|v| v.as_str())
                    .or(active_proj.as_deref())
                {
                    Some(i) => i.to_string(),
                    None => return "[Error] id is required (no active project)".to_string(),
                };
                let depth = args.get("depth").and_then(|v| v.as_u64()).unwrap_or(3) as usize;
                let limit = args.get("limit").and_then(|v| v.as_u64()).unwrap_or(25) as usize;
                let mode = args
                    .get("mode")
                    .and_then(|v| v.as_str())
                    .unwrap_or("callees");
                let format = args
                    .get("format")
                    .and_then(|v| v.as_str())
                    .unwrap_or("markdown");

                match self.ctx.db.with_conn(|conn| {
                    let Some(from) = crate::graph::callpath::resolve_symbol(conn, &id, from_symbol)? else {
                        return Ok(format!("[project_call_path] символ не найден: {from_symbol}"));
                    };

                    if let Some(to_symbol) = args.get("to_symbol").and_then(|v| v.as_str()) {
                        let Some(to) = crate::graph::callpath::resolve_symbol(conn, &id, to_symbol)? else {
                            return Ok(format!("[project_call_path] целевой символ не найден: {to_symbol}"));
                        };
                        return Ok(match crate::graph::callpath::call_path(conn, &id, &from, &to, depth)? {
                            Some(path) if format == "mermaid" => {
                                crate::graph::callpath::format_path_mermaid(&path)
                            }
                            Some(path) => crate::graph::callpath::format_path(&path),
                            None => format!(
                                "[project_call_path] пути от `{}` к `{}` на глубине ≤ {depth} не найдено",
                                from.label,
                                to.label
                            ),
                        });
                    }

                    let dir = match mode {
                        "callers" => crate::graph::callpath::Dir::Callers,
                        _ => crate::graph::callpath::Dir::Callees,
                    };
                    let links = crate::graph::callpath::neighbors(conn, &id, from.id, dir, depth, limit)?;
                    if format == "mermaid" {
                        return Ok(crate::graph::callpath::format_links_mermaid(&from, dir, &links));
                    }
                    let header = match dir {
                        crate::graph::callpath::Dir::Callers => {
                            format!("Callers `{}` ({})", from.label, from.location())
                        }
                        crate::graph::callpath::Dir::Callees => {
                            format!("Callees `{}` ({})", from.label, from.location())
                        }
                    };
                    Ok(crate::graph::callpath::format_links(&header, &links))
                }) {
                    Ok(text) => text,
                    Err(e) => format!("[Error] {e}"),
                }
            }
            "project_report" => {
                let active_proj = self.ctx.active_project_id.read().await.clone();
                let id = match args
                    .get("id")
                    .and_then(|v| v.as_str())
                    .or(active_proj.as_deref())
                {
                    Some(i) => i,
                    None => return "[Error] id is required".to_string(),
                };

                match self.ctx.db.with_conn(|conn| {
                    crate::graph::GraphAnalytics::generate_project_report(conn, id)
                }) {
                    Ok(rep) => rep.markdown_summary,
                    Err(e) => format!("[Error] {e}"),
                }
            }
            "project_impact" => {
                let symbol_or_path = match args.get("symbol_or_path").and_then(|v| v.as_str()) {
                    Some(s) => s,
                    None => return "[Error] symbol_or_path is required".to_string(),
                };
                let active_proj = self.ctx.active_project_id.read().await.clone();
                let id = match args
                    .get("id")
                    .and_then(|v| v.as_str())
                    .or(active_proj.as_deref())
                {
                    Some(i) => i,
                    None => return "[Error] id is required (no active project)".to_string(),
                };
                let depth = args.get("depth").and_then(|v| v.as_u64()).unwrap_or(3) as usize;
                // 71.6: порог confidence рёбер (дефолт 0.5 — включает
                // эвристики виртуальных вызовов и co-change; 0.7+ — точные)
                let min_confidence = args
                    .get("min_confidence")
                    .and_then(|v| v.as_f64())
                    .unwrap_or(0.5);

                match self.ctx.db.with_conn(|conn| {
                    crate::graph::GraphAnalytics::analyze_impact(
                        conn,
                        id,
                        symbol_or_path,
                        depth,
                        min_confidence,
                    )
                }) {
                    Ok(imp) => {
                        if let Ok(pks) = self.ctx.db.with_conn(|conn| {
                            let mut stmt = conn.prepare(
                                "SELECT id FROM graph_nodes WHERE project_id = ?1 AND (node_id = ?2 OR label = ?2) LIMIT 16",
                            )?;
                            let rows = stmt.query_map(rusqlite::params![id, imp.target_symbol], |r| r.get::<_, i64>(0))?;
                            Ok(rows.flatten().collect::<Vec<_>>())
                        }) {
                            self.ctx.telemetry.record_graph_hits(&pks);
                            let _ = self.ctx.telemetry.maybe_flush(&self.ctx.db);
                        }
                        imp.markdown_summary
                    }
                    Err(e) => format!("[Error] {e}"),
                }
            }
            "secrets_status" => {
                match self.ctx.secrets.status() {
                    Ok(st) => {
                        serde_json::to_string_pretty(&st).unwrap_or_else(|e| format!("[Error] {e}"))
                    }
                    Err(e) => format!("[Error] {e}"),
                }
            }
            "secrets_set" => {
                let name = match args.get("name").and_then(|v| v.as_str()) {
                    Some(n) => n,
                    None => return "[Error] name is required".to_string(),
                };
                let value = match args.get("value").and_then(|v| v.as_str()) {
                    Some(v) => v,
                    None => return "[Error] value is required".to_string(),
                };
                let hint = args.get("hint").and_then(|v| v.as_str());

                self.secrets_op_with_pin_dialog(SecretsOp::Set { name, value, hint })
                    .await
            }
            "secrets_get" => {
                let name = match args.get("name").and_then(|v| v.as_str()) {
                    Some(n) => n,
                    None => return "[Error] name is required".to_string(),
                };

                self.secrets_op_with_pin_dialog(SecretsOp::Get { name }).await
            }
            "secrets_delete" => {
                let name = match args.get("name").and_then(|v| v.as_str()) {
                    Some(n) => n,
                    None => return "[Error] name is required".to_string(),
                };

                match self.ctx.secrets.delete(name) {
                    Ok(true) => {
                        self.audit_op(
                            "secrets_delete",
                            vec![name.to_string()],
                            serde_json::json!({}),
                            "secrets_delete",
                        );
                        format!("✓ Секрет \"{name}\" успешно удален")
                    }
                    Ok(false) => format!("[Error] секрет \"{name}\" не найден"),
                    Err(e) => format!("{e}"),
                }
            }
            "secrets_lock" => {
                self.ctx.secrets.lock();
                "✓ Хранилище секретов заблокировано".to_string()
            }
            // v1.9.9 Ф64: уроки (lessons) — контракт 41 → 45
            "lesson_save" => {
                let content = match args.get("content").and_then(|v| v.as_str()) {
                    Some(c) if !c.trim().is_empty() => c,
                    _ => {
                        return "[Error] content обязателен [Подсказка: текст урока — что делать, чего избегать, когда применимо]"
                            .to_string()
                    }
                };
                let req = crate::lifecycle::LessonSaveRequest {
                    content: content.to_string(),
                    context: args.get("context").and_then(|v| v.as_str()).map(String::from),
                    confidence: args.get("confidence").and_then(|v| v.as_f64()),
                    project: args.get("project").and_then(|v| v.as_str()).map(String::from),
                    tags: args
                        .get("tags")
                        .and_then(|v| v.as_array())
                        .map(|a| {
                            a.iter()
                                .filter_map(|x| x.as_str().map(String::from))
                                .collect()
                        })
                        .unwrap_or_default(),
                    source: args.get("source").and_then(|v| v.as_str()).map(String::from),
                    source_ids: Vec::new(),
                    actor: "agent".to_string(),
                    tool: "lesson_save".to_string(),
                };
                match self.ctx.lessons.save(req) {
                    Ok(out) => serde_json::to_string(&out)
                        .unwrap_or_else(|e| format!("[Error] {e}")),
                    Err(e) => format!("{e}"),
                }
            }
            "lesson_recall" => {
                let query = match args.get("query").and_then(|v| v.as_str()) {
                    Some(q) if !q.trim().is_empty() => q,
                    _ => {
                        return "[Error] query обязателен [Подсказка: опишите ситуацию/решение — найдутся подходящие уроки]"
                            .to_string()
                    }
                };
                let project = args.get("project").and_then(|v| v.as_str());
                let min_confidence =
                    args.get("min_confidence").and_then(|v| v.as_f64()).unwrap_or(0.1);
                let limit = args
                    .get("limit")
                    .and_then(|v| v.as_u64())
                    .unwrap_or(10) as usize;
                match self.ctx.lessons.recall(query, project, min_confidence, limit, "agent", "lesson_recall") {
                    Ok(lessons) => serde_json::json!({ "lessons": lessons }).to_string(),
                    Err(e) => format!("{e}"),
                }
            }
            "lesson_list" => {
                let project = args.get("project").and_then(|v| v.as_str());
                let source = args.get("source").and_then(|v| v.as_str());
                let min_confidence =
                    args.get("min_confidence").and_then(|v| v.as_f64()).unwrap_or(0.0);
                let limit = args
                    .get("limit")
                    .and_then(|v| v.as_u64())
                    .unwrap_or(50) as usize;
                match self.ctx.lessons.list(project, source, min_confidence, limit) {
                    Ok(lessons) => serde_json::json!({ "lessons": lessons }).to_string(),
                    Err(e) => format!("{e}"),
                }
            }
            "lesson_delete" => {
                let lesson_id = match args.get("lesson_id").and_then(|v| v.as_str()) {
                    Some(id) => id,
                    None => return "[Error] lesson_id обязателен [Подсказка: ID из lesson_recall/lesson_list, формат lsn_…]".to_string(),
                };
                match self.ctx.lessons.delete(lesson_id, "agent", "lesson_delete") {
                    Ok(true) => format!("✓ Урок {lesson_id} помечен удалённым (tombstone, ADR-11)"),
                    Ok(false) => "[Error] урок не найден или уже удалён".to_string(),
                    Err(e) => format!("{e}"),
                }
            }
            // v1.9.9 Ф65: слоты рабочего контекста — контракт 45 → 51
            "slot_list" => {
                let project = self.slot_project(&args).await;
                if let Some(p) = project.as_deref() {
                    let _ = self.ctx.slots.ensure_defaults(p);
                }
                match self.ctx.slots.list(project.as_deref()) {
                    Ok(slots) => serde_json::json!({ "slots": slots }).to_string(),
                    Err(e) => format!("{e}"),
                }
            }
            "slot_get" => {
                let label = match args.get("label").and_then(|v| v.as_str()) {
                    Some(l) => l,
                    None => return "[Error] label обязателен [Подсказка: имя слота вида pending_items]".to_string(),
                };
                let project = self.slot_project(&args).await;
                match self.ctx.slots.get(label, project.as_deref()) {
                    Ok(slot) => serde_json::to_string(&slot).unwrap_or_else(|e| format!("[Error] {e}")),
                    Err(e) => format!("{e}"),
                }
            }
            "slot_create" => {
                let label = match args.get("label").and_then(|v| v.as_str()) {
                    Some(l) => l,
                    None => return "[Error] label обязателен [Подсказка: lowercase, начинается с буквы, [a-z0-9_]]".to_string(),
                };
                let content = args.get("content").and_then(|v| v.as_str()).unwrap_or("");
                let size_limit = args.get("size_limit").and_then(|v| v.as_i64());
                let description = args.get("description").and_then(|v| v.as_str());
                let pinned = args.get("pinned").and_then(|v| v.as_bool()).unwrap_or(true);
                let scope = args.get("scope").and_then(|v| v.as_str()).unwrap_or("project");
                let project = self.slot_project(&args).await;
                match self.ctx.slots.create(
                    label,
                    content,
                    size_limit,
                    description,
                    pinned,
                    scope,
                    project.as_deref(),
                    "agent",
                    "slot_create",
                ) {
                    Ok(slot) => serde_json::to_string(&slot).unwrap_or_else(|e| format!("[Error] {e}")),
                    Err(e) => format!("{e}"),
                }
            }
            "slot_append" => {
                let (label, text) = match (
                    args.get("label").and_then(|v| v.as_str()),
                    args.get("text").and_then(|v| v.as_str()),
                ) {
                    (Some(l), Some(t)) => (l, t),
                    _ => return "[Error] label и text обязательны".to_string(),
                };
                let project = self.slot_project(&args).await;
                match self.ctx.slots.append(label, project.as_deref(), text, "agent", "slot_append") {
                    Ok(slot) => serde_json::to_string(&slot).unwrap_or_else(|e| format!("[Error] {e}")),
                    Err(e) => format!("{e}"),
                }
            }
            "slot_replace" => {
                let (label, content) = match (
                    args.get("label").and_then(|v| v.as_str()),
                    args.get("content").and_then(|v| v.as_str()),
                ) {
                    (Some(l), Some(c)) => (l, c),
                    _ => return "[Error] label и content обязательны".to_string(),
                };
                let project = self.slot_project(&args).await;
                match self
                    .ctx
                    .slots
                    .replace(label, project.as_deref(), content, "agent", "slot_replace")
                {
                    Ok(slot) => serde_json::to_string(&slot).unwrap_or_else(|e| format!("[Error] {e}")),
                    Err(e) => format!("{e}"),
                }
            }
            "slot_delete" => {
                let label = match args.get("label").and_then(|v| v.as_str()) {
                    Some(l) => l,
                    None => return "[Error] label обязателен".to_string(),
                };
                let project = self.slot_project(&args).await;
                match self.ctx.slots.delete(label, project.as_deref(), "agent", "slot_delete") {
                    Ok(true) => format!("✓ Слот \"{label}\" удалён"),
                    Ok(false) => "[Error] слот не найден".to_string(),
                    Err(e) => format!("{e}"),
                }
            }
            // v1.9.9 Ф66 + v2.1.0 Ф83.2: хронология (якорь или epoch-ms курсор after_ms)
            "memory_timeline" => {
                let after_ms = args.get("after_ms").and_then(|v| v.as_i64());
                let limit = args
                    .get("limit")
                    .and_then(|v| v.as_u64())
                    .unwrap_or(10)
                    .clamp(1, 50) as usize;
                let anchor = args.get("anchor").and_then(|v| v.as_str()).unwrap_or("");
                let before = args.get("before").and_then(|v| v.as_u64()).unwrap_or(5).clamp(0, 50) as usize;
                let after = args.get("after").and_then(|v| v.as_u64()).unwrap_or(5).clamp(0, 50) as usize;
                match crate::lifecycle::timeline::load_entries(&self.ctx.workspace) {
                    Ok(entries) => {
                        if let Some(cursor_ms) = after_ms {
                            let (page, next_ms) =
                                crate::lifecycle::timeline::window_after_ms(&entries, cursor_ms, limit);
                            if page.is_empty() {
                                return format!(
                                    "Новых записей после after_ms={cursor_ms} нет\nnext_after_ms={cursor_ms}"
                                );
                            }
                            let rendered = crate::lifecycle::timeline::render_timeline(&page);
                            return format!(
                                "{rendered}\nnext_after_ms={}",
                                next_ms.unwrap_or(cursor_ms)
                            );
                        }
                        if entries.is_empty() {
                            return "Хронология пуста (daily-логов нет)".to_string();
                        }
                        let idx = crate::lifecycle::timeline::resolve_anchor(&entries, anchor);
                        if !anchor.trim().is_empty() && idx.is_none() {
                            return format!(
                                "[Error] якорь \"{anchor}\" не найден в daily-логах [Подсказка: ISO-дата вида 2026-11-14 или подстрока из диалога]"
                            );
                        }
                        let win = crate::lifecycle::timeline::window(&entries, idx, before, after);
                        if win.is_empty() {
                            return "Хронология пуста (daily-логов нет)".to_string();
                        }
                        crate::lifecycle::timeline::render_timeline(&win)
                    }
                    Err(e) => format!("[Error] {e}"),
                }
            }
            "session_recap" => {
                let session_id = args.get("session_id").and_then(|v| v.as_str()).map(String::from);
                let save = args.get("save").and_then(|v| v.as_bool()).unwrap_or(false);
                match crate::lifecycle::timeline::recap_session(
                    &self.ctx.workspace,
                    &self.ctx.db,
                    self.ctx.llm.as_ref(),
                    Some(self.ctx.memory.as_ref()),
                    session_id.as_deref(),
                    save,
                )
                .await
                {
                    Ok(v) => serde_json::to_string(&v).unwrap_or_else(|e| format!("[Error] {e}")),
                    Err(e) => format!("{e}"),
                }
            }
            // v1.9.9 Ф67: провенанс факта — контракт 53 → 54
            "memory_verify" => {
                let memory_id = match args.get("memory_id").and_then(|v| v.as_str()) {
                    Some(m) => m,
                    None => return "[Error] memory_id обязателен [Подсказка: числовой id или key из memory_save]".to_string(),
                };
                match crate::lifecycle::timeline::verify_memory(&self.ctx.workspace, &self.ctx.db, memory_id) {
                    Ok(v) => serde_json::to_string(&v).unwrap_or_else(|e| format!("[Error] {e}")),
                    Err(e) => format!("{e}"),
                }
            }
            // Ф68: просмотр аудит-леджера — контракт 54 → 55
            "memory_audit" => {
                let operation = args.get("operation").and_then(|v| v.as_str());
                let limit = args
                    .get("limit")
                    .and_then(|v| v.as_u64())
                    .unwrap_or(50)
                    .clamp(1, 200) as usize;
                match crate::lifecycle::audit::list(&self.ctx.db, operation, limit) {
                    Ok(entries) => serde_json::json!({ "entries": entries, "count": entries.len() })
                        .to_string(),
                    Err(e) => format!("[Error] {e}"),
                }
            }
            // v1.9.9: окно просмотра (Фаза 72) — detached-процесс, не блокирует сервер.
            "viewer_open" => match crate::viewer::open_detached(&self.ctx.settings.data_dir) {
                Ok(crate::viewer::OpenStatus::Opened) => {
                    serde_json::json!({ "status": "opened" }).to_string()
                }
                Ok(crate::viewer::OpenStatus::AlreadyRunning) => {
                    serde_json::json!({ "status": "already_running" }).to_string()
                }
                Ok(crate::viewer::OpenStatus::GuiUnavailable) => {
                    "[Error] сборка без gui: окно просмотра недоступно \
                     [Подсказка] пересоберите ob2h с --features gui либо откройте данные через CLI: \
                     ob2h stats, ob2h audit, ob2h secrets status"
                        .to_string()
                }
                Err(e) => format!("[Error] {e}"),
            },
            "knowledge_reconcile" => {
                let pid = args
                    .get("project_id")
                    .and_then(|v| v.as_str())
                    .filter(|s| !s.is_empty());
                let min_imp = args
                    .get("min_importance")
                    .and_then(|v| v.as_f64())
                    .unwrap_or(0.6);
                let apply = args
                    .get("apply")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false);
                let online = args
                    .get("online")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false);
                let llm_ref: Option<&dyn crate::llm::LLMClient> = if online {
                    Some(self.ctx.llm.as_ref())
                } else {
                    None
                };
                let budget = crate::dream::conflicts::DreamBudget::from_env();
                match crate::dream::conflicts::reconcile_knowledge_db(
                    &self.ctx.db,
                    llm_ref,
                    pid,
                    min_imp,
                    apply,
                    true,
                    budget,
                    None,
                )
                .await
                {
                    Ok(report) => serde_json::to_string_pretty(&report)
                        .unwrap_or_else(|e| format!("[Error] {e}")),
                    Err(e) => format!("[Error] {e}"),
                }
            }
            // v2.1.0 Ф81.1: живое чтение секции Markdown с диска (контракт 57 → 58)
            "doc_section" => {
                let path = match args.get("path").and_then(|v| v.as_str()) {
                    Some(p) if !p.trim().is_empty() => p,
                    _ => return "[Error] path is required [Подсказка: относительный путь к .md внутри корня проекта]".to_string(),
                };
                let heading = match args.get("heading").and_then(|v| v.as_str()) {
                    Some(h) if !h.trim().is_empty() => h,
                    _ => return "[Error] heading is required [Подсказка: заголовок секции Markdown]".to_string(),
                };
                let active_proj = self.ctx.active_project_id.read().await.clone();
                let id = match args
                    .get("id")
                    .and_then(|v| v.as_str())
                    .or(active_proj.as_deref())
                {
                    Some(i) => i.to_string(),
                    None => return "[Error] id is required (no active project)".to_string(),
                };
                let root_path: Option<String> = match self.ctx.db.with_conn(|conn| {
                    use rusqlite::OptionalExtension;
                    conn.query_row(
                        "SELECT root_path FROM projects WHERE id = ?1",
                        rusqlite::params![id],
                        |r| r.get::<_, String>(0),
                    )
                    .optional()
                }) {
                    Ok(r) => r,
                    Err(e) => return format!("[Error] {e}"),
                };
                let Some(root_path) = root_path else {
                    return format!("[Error] проект не найден: {id}");
                };
                match crate::project::doc_section::read_doc_section(
                    std::path::Path::new(&root_path),
                    path,
                    heading,
                    &self.ctx.db,
                ) {
                    Ok(text) => text,
                    Err(e) => format!("[Error] {e}"),
                }
            }
            // v2.1.0 Ф81.2: PR blast-radius отчёт по git diff (контракт 58 → 59)
            "project_pr_impact" => {
                let base_ref = match args.get("base_ref").and_then(|v| v.as_str()) {
                    Some(r) if !r.trim().is_empty() => r,
                    _ => return "[Error] base_ref is required [Подсказка: например, main или HEAD~1]".to_string(),
                };
                let head_ref = args
                    .get("head_ref")
                    .and_then(|v| v.as_str())
                    .filter(|s| !s.trim().is_empty())
                    .unwrap_or("HEAD");
                let active_proj = self.ctx.active_project_id.read().await.clone();
                let id = match args
                    .get("id")
                    .and_then(|v| v.as_str())
                    .or(active_proj.as_deref())
                {
                    Some(i) => i.to_string(),
                    None => return "[Error] id is required (no active project)".to_string(),
                };
                let min_confidence = args
                    .get("min_confidence")
                    .and_then(|v| v.as_f64())
                    .unwrap_or(0.5);
                let format = args
                    .get("format")
                    .and_then(|v| v.as_str())
                    .unwrap_or("markdown");

                let root_path: Option<String> = match self.ctx.db.with_conn(|conn| {
                    use rusqlite::OptionalExtension;
                    conn.query_row(
                        "SELECT root_path FROM projects WHERE id = ?1",
                        rusqlite::params![id],
                        |r| r.get::<_, String>(0),
                    )
                    .optional()
                }) {
                    Ok(r) => r,
                    Err(e) => return format!("[Error] {e}"),
                };
                let Some(root_path) = root_path else {
                    return format!("[Error] проект не найден: {id}");
                };

                match self.ctx.db.with_conn(|conn| {
                    Ok::<anyhow::Result<crate::graph::analytics::PrImpactReport>, rusqlite::Error>(
                        crate::graph::GraphAnalytics::analyze_pr_impact(
                            conn,
                            &id,
                            &root_path,
                            base_ref,
                            head_ref,
                            min_confidence,
                        ),
                    )
                }) {
                    Ok(Ok(rep)) => {
                        if format == "mermaid" {
                            format!("{}\n\n### 🗺️ Диаграмма влияния\n\n{}", rep.markdown_summary, rep.mermaid_diagram)
                        } else {
                            rep.markdown_summary
                        }
                    }
                    Ok(Err(e)) => format!("[Error] {e}"),
                    Err(e) => format!("[Error] {e}"),
                }
            }
            other => format!("[Error] Unknown tool {other}"),
        }
    }

    async fn read_resource(&self, uri: &str, active_proj: Option<&str>) -> (String, &'static str) {
        match uri {
            // Ф38.3: edit-time blast radius (warn-only, дефолт off)
            "project://current/blast-radius" => {
                let enabled = crate::graph::blast::warn_enabled_from_env();
                let text = self
                    .ctx
                    .db
                    .with_conn(|conn| {
                        Ok::<String, rusqlite::Error>(crate::graph::blast::warn_block(
                            conn,
                            active_proj,
                            enabled,
                        ))
                    })
                    .unwrap_or_default();
                (text, "text/plain")
            }
            "project://current/overview" => {
                if let Some(pid) = active_proj {
                    match self.ctx.db.with_conn(|conn| {
                        crate::graph::GraphAnalytics::generate_project_report(conn, pid)
                    }) {
                        Ok(rep) => (rep.markdown_summary, "text/markdown"),
                        Err(e) => (format!("Ошибка генерации отчета: {e}"), "text/markdown"),
                    }
                } else {
                    (
                        "Активный проект не привязан к сессии.".to_string(),
                        "text/markdown",
                    )
                }
            }
            "project://current/god-nodes" => {
                if let Some(pid) = active_proj {
                    let text = self.ctx.db.with_conn(|conn| {
                        let mut stmt = conn.prepare(
                            r#"
                            SELECT label, node_type, file_path, line_start, description
                            FROM graph_nodes
                            WHERE project_id = ?1 AND is_god_node = 1 AND (deleted_at IS NULL OR deleted_at = '')
                            "#,
                        )?;
                        let rows = stmt.query_map(rusqlite::params![pid], |r| {
                            Ok((
                                r.get::<_, String>(0)?,
                                r.get::<_, String>(1)?,
                                r.get::<_, Option<String>>(2)?,
                                r.get::<_, Option<i64>>(3)?,
                                r.get::<_, Option<String>>(4)?,
                            ))
                        })?;
                        let mut lines = vec!["# Ключевые архитектурные хабы (God Nodes)\n".to_string()];
                        for r in rows.flatten() {
                            let (lbl, ntype, fpath, lstart, desc) = r;
                            let loc = if let (Some(f), Some(l)) = (fpath, lstart) {
                                format!("{}:{}", f, l)
                            } else {
                                "-".to_string()
                            };
                            lines.push(format!("- **`{lbl}`** (`{ntype}`) в `{loc}`: {}", desc.unwrap_or_default()));
                        }
                        Ok(lines.join("\n"))
                    }).unwrap_or_else(|e| format!("Ошибка: {e}"));
                    (text, "text/markdown")
                } else {
                    (
                        "Активный проект не привязан к сессии.".to_string(),
                        "text/markdown",
                    )
                }
            }
            "project://current/schema" => {
                if let Some(pid) = active_proj {
                    let text = self.ctx.db.with_conn(|conn| {
                        let mut stmt = conn.prepare(
                            r#"
                            SELECT label, file_path, description
                            FROM graph_nodes
                            WHERE project_id = ?1 AND node_type = 'Table' AND (deleted_at IS NULL OR deleted_at = '')
                            "#,
                        )?;
                        let rows = stmt.query_map(rusqlite::params![pid], |r| {
                            Ok((
                                r.get::<_, String>(0)?,
                                r.get::<_, Option<String>>(1)?,
                                r.get::<_, Option<String>>(2)?,
                            ))
                        })?;
                        let mut lines = vec!["# Схема данных и таблицы проекта\n".to_string()];
                        for r in rows.flatten() {
                            let (lbl, fpath, desc) = r;
                            lines.push(format!("### Таблица `{lbl}` (файл: `{}`)", fpath.unwrap_or_default()));
                            if let Some(d) = desc {
                                lines.push(d);
                            }
                            lines.push("".to_string());
                        }
                        Ok(lines.join("\n"))
                    }).unwrap_or_else(|e| format!("Ошибка: {e}"));
                    (text, "text/markdown")
                } else {
                    (
                        "Активный проект не привязан к сессии.".to_string(),
                        "text/markdown",
                    )
                }
            }
            "memory://context" => {
                let opts = crate::memory::ContextOptions {
                    max_chars: Some(self.ctx.settings.prefetch_max_chars),
                    half_life_days: self.ctx.settings.recency_half_life_days,
                    trust_weight: self.ctx.settings.context_trust_weight,
                    project: active_proj.map(String::from),
                    ..Default::default()
                };
                match self.ctx.memory.build_context(20, None, &opts).await {
                    Ok(ctx) => (ctx, "text/markdown"),
                    Err(e) => (
                        format!("Ошибка получения контекста памяти: {e}"),
                        "text/markdown",
                    ),
                }
            }
            _ => (format!("Ресурс не найден: {uri}"), "text/plain"),
        }
    }

    async fn get_prompt(
        &self,
        name: &str,
        args: &serde_json::Value,
        active_proj: Option<&str>,
    ) -> serde_json::Value {
        match name {
            "explain_component" => {
                let comp_name = args
                    .get("component_name")
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
                let pid = active_proj.unwrap_or("");

                let mut context_lines = Vec::new();
                let _ = self.ctx.db.with_conn(|conn| {
                    let mut stmt = conn.prepare(
                        r#"
                        SELECT id, label, node_type, file_path, line_start, line_end, description, is_god_node
                        FROM graph_nodes
                        WHERE (project_id = ?1 OR ?1 = '')
                          AND (label = ?2 OR label LIKE ?3)
                          AND (deleted_at IS NULL OR deleted_at = '')
                        LIMIT 1
                        "#,
                    )?;
                    if let Ok(node) = stmt.query_row(rusqlite::params![pid, comp_name, format!("%{comp_name}%")], |r| {
                        Ok((
                            r.get::<_, i64>(0)?,
                            r.get::<_, String>(1)?,
                            r.get::<_, String>(2)?,
                            r.get::<_, Option<String>>(3)?,
                            r.get::<_, Option<i64>>(4)?,
                            r.get::<_, Option<i64>>(5)?,
                            r.get::<_, Option<String>>(6)?,
                            r.get::<_, i64>(7).unwrap_or(0) == 1,
                        ))
                    }) {
                        let (nid, lbl, ntype, fpath, lstart, lend, desc, is_god) = node;
                        context_lines.push(format!("Компонент: `{lbl}` [{ntype}]"));
                        if let (Some(f), Some(ls), Some(le)) = (fpath, lstart, lend) {
                            context_lines.push(format!("Расположение: {}:{}-{}", f, ls, le));
                        }
                        if is_god {
                            context_lines.push("Статус: 👑 Ключевой хаб архитектуры (God Node)".to_string());
                        }
                        if let Some(d) = desc {
                            context_lines.push(format!("Описание: {d}"));
                        }

                        // Кто вызывает
                        let mut in_stmt = conn.prepare(
                            r#"
                            SELECT s.label, s.node_type, e.label
                            FROM graph_edges e
                            JOIN graph_nodes s ON s.id = e.source_id
                            WHERE e.target_id = ?1 AND (e.deleted_at IS NULL OR e.deleted_at = '')
                            LIMIT 10
                            "#,
                        )?;
                        let in_rows = in_stmt.query_map(rusqlite::params![nid], |r| {
                            Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?))
                        })?;
                        let mut callers = Vec::new();
                        for r in in_rows.flatten() {
                            callers.push(format!("`{}` [{}] через {}", r.0, r.1, r.2));
                        }
                        if !callers.is_empty() {
                            context_lines.push(format!("Вызывается из: {}", callers.join(", ")));
                        }

                        // Кого вызывает
                        let mut out_stmt = conn.prepare(
                            r#"
                            SELECT t.label, t.node_type, e.label
                            FROM graph_edges e
                            JOIN graph_nodes t ON t.id = e.target_id
                            WHERE e.source_id = ?1 AND (e.deleted_at IS NULL OR e.deleted_at = '')
                            LIMIT 10
                            "#,
                        )?;
                        let out_rows = out_stmt.query_map(rusqlite::params![nid], |r| {
                            Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?))
                        })?;
                        let mut callees = Vec::new();
                        for r in out_rows.flatten() {
                            callees.push(format!("`{}` [{}] через {}", r.0, r.1, r.2));
                        }
                        if !callees.is_empty() {
                            context_lines.push(format!("Зависит от: {}", callees.join(", ")));
                        }
                    }
                    Ok(())
                });

                let ctx_str = if context_lines.is_empty() {
                    format!("Компонент `{comp_name}` в графе проекта не найден.")
                } else {
                    context_lines.join("\n")
                };

                serde_json::json!({
                    "description": format!("Контекстное объяснение компонента {comp_name}"),
                    "messages": [
                        {
                            "role": "user",
                            "content": {
                                "type": "text",
                                "text": format!(
                                    "Изучи контекст компонента из графа проекта:\n\n{}\n\nОбъясни архитектурную роль компонента `{comp_name}`, его ответственность и возможные риски изменений.",
                                    ctx_str
                                )
                            }
                        }
                    ]
                })
            }
            "plan_feature" => {
                let task = args
                    .get("task_description")
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
                let pid = active_proj.unwrap_or("");

                let overview = if !pid.is_empty() {
                    self.ctx
                        .db
                        .with_conn(|conn| {
                            crate::graph::GraphAnalytics::generate_project_report(conn, pid)
                        })
                        .map(|r| r.markdown_summary)
                        .unwrap_or_default()
                } else {
                    String::new()
                };

                serde_json::json!({
                    "description": "Архитектурное планирование новой фичи на базе графа проекта",
                    "messages": [
                        {
                            "role": "user",
                            "content": {
                                "type": "text",
                                "text": format!(
                                    "Задача на реализацию:\n{}\n\nАрхитектурный контекст проекта:\n{}\n\nСоставь подробный план реализации фичи: определи затронутые модули, ключевые хабы связности и шаги тестирования без риска регрессии.",
                                    task,
                                    if overview.is_empty() { "Проект не выбран." } else { &overview }
                                )
                            }
                        }
                    ]
                })
            }
            _ => serde_json::json!({
                "description": "Неизвестный шаблон промпта",
                "messages": []
            }),
        }
    }
}
