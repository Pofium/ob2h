//! 59 инструментов MCP (память, воркспейс, сессии, граф, дриминг, бэкапы, проекты,
//! Ralph, секреты, уроки, слоты, хронология/рекап, провенанс, аудит, просмотр,
//! сверка конфликтов, doc_section и PR impact).

use super::protocol::McpToolDef;

/// Ф35.3: MCP tool annotations — подсказки harness'ам (контракт аргументов не трогается).
/// `readOnlyHint` — инструмент ничего не меняет; `destructiveHint` — может затирать данные.
/// Прочие (пишущие, но не разрушительные) остаются без аннотаций — «неизвестно» честнее.
pub fn annotations_for(name: &str) -> Option<serde_json::Value> {
    const READ_ONLY: &[&str] = &[
        "memory_search",
        "memory_context",
        "graph_search",
        "graph_reason",
        "graph_stats",
        "omnes_stats",
        "ast_history",
        "dream_log",
        "dream_status",
        "project_context",
        "project_graph_search",
        "project_impact",
        "project_pr_impact",
        "project_report",
        "project_call_path",
        "project_scan_status",
        "doc_section",
        "ralph_report",
        "workspace_read",
        "secrets_status",
        "secrets_get",
        "lesson_recall",
        "lesson_list",
        "slot_list",
        "slot_get",
        "memory_timeline",
        "memory_verify",
        "memory_audit",
    ];
    const DESTRUCTIVE: &[&str] = &[
        "memory_forget",
        "dream_restore",
        "secrets_delete",
        "lesson_delete",
        "slot_delete",
    ];

    if READ_ONLY.contains(&name) {
        return Some(serde_json::json!({ "readOnlyHint": true, "destructiveHint": false }));
    }
    if DESTRUCTIVE.contains(&name) {
        return Some(serde_json::json!({ "readOnlyHint": false, "destructiveHint": true }));
    }
    None
}

pub fn list_tools() -> Vec<McpToolDef> {
    vec![
        // 1. memory_save
        McpToolDef {
            name: "memory_save".to_string(),
            description: "Сохранить факт в долгосрочную память. key опционален (сгенерируется). importance 0..1 — насколько важно помнить. category — произвольная метка. project_id — привязка к проекту (опционально).".to_string(),
            input_schema: serde_json::json!({
                "type": "object",
                "properties": {
                    "content": { "type": "string", "description": "Содержание факта" },
                    "key": { "type": "string", "description": "Стабильный ключ дедупликации (опционально)" },
                    "category": { "type": "string", "description": "Категория (дефолт: general)" },
                    "importance": { "type": "number", "description": "Важность от 0.0 до 1.0 (дефолт: 0.5)" },
                    "source": { "type": "string", "description": "Источник (chat|dream|extract|manual)" },
                    "project_id": { "type": "string", "description": "Идентификатор проекта (опционально)" }
                },
                "required": ["content"]
            }),
        },
        // 2. memory_search
        McpToolDef {
            name: "memory_search".to_string(),
            description: "Поиск по памяти: hybrid (по умолчанию, FTS+вектор RRF) | fts | vector | graph (PPR-расширение по memory_links, Ф33). project_id фильтрует по проекту. related=true добавляет соседей отдельным блоком: [related] — 1-hop по автосвязям, [ppr] — Personalized PageRank (mode=graph, fallback на 1-hop).".to_string(),
            input_schema: serde_json::json!({
                "type": "object",
                "properties": {
                    "query": { "type": "string", "description": "Поисковый запрос" },
                    "limit": { "type": "integer", "description": "Количество результатов (дефолт: 5)" },
                    "mode": { "type": "string", "enum": ["hybrid", "fts", "vector", "graph"], "description": "Режим поиска; graph — гибридные хиты + PPR-расширение (Ф33)" },
                    "project_id": { "type": "string", "description": "Идентификатор проекта для фильтрации (опционально)" },
                    "related": { "type": "boolean", "description": "Добавить связанные записи (1-hop по memory_links; при mode=graph — PPR-подграф), дефолт: false" }
                },
                "required": ["query"]
            }),
        },
        // 3. memory_update
        McpToolDef {
            name: "memory_update".to_string(),
            description: "Обновить воспоминание по ключу (любое из полей).".to_string(),
            input_schema: serde_json::json!({
                "type": "object",
                "properties": {
                    "key": { "type": "string", "description": "Ключ воспоминания" },
                    "content": { "type": "string", "description": "Новый текст" },
                    "importance": { "type": "number", "description": "Новая важность" },
                    "category": { "type": "string", "description": "Новая категория" },
                    "project_id": { "type": "string", "description": "Новый проект (опционально)" }
                },
                "required": ["key"]
            }),
        },
        // 4. memory_forget
        McpToolDef {
            name: "memory_forget".to_string(),
            description: "Удалить воспоминание по ключу (tombstone). reason попадает в аудит-леджер (governance-семантика, Ф68).".to_string(),
            input_schema: serde_json::json!({
                "type": "object",
                "properties": {
                    "key": { "type": "string", "description": "Ключ воспоминания" },
                    "reason": { "type": "string", "description": "Причина удаления — пишется в audit_log (опционально)" }
                },
                "required": ["key"]
            }),
        },
        // 5. memory_context
        McpToolDef {
            name: "memory_context".to_string(),
            description: "Блок <agent_memory> с самыми важными фактами — для вставки в промпт. query повышает релевантность отбора. project_id фильтрует контекст проекта. author исключает записи с чужим meta.author. post_compact=true — детерминированный LLM-free режим восстановления после компактификации (gotcha/error > decision > slot > memory + pointer-фолбэк).".to_string(),
            input_schema: serde_json::json!({
                "type": "object",
                "properties": {
                    "query": { "type": "string", "description": "Контекстный запрос" },
                    "max_tokens": { "type": "integer", "description": "Максимальный объем токенов" },
                    "max_chars": { "type": "integer", "description": "Бюджет символов блока (дефолт: OB2H_PREFETCH_MAX_CHARS=8000; при post_compact=true — 2048)" },
                    "author": { "type": "string", "description": "Автор хода: записи с чужим meta.author исключаются (Ф25.2)" },
                    "project_id": { "type": "string", "description": "Идентификатор проекта (опционально)" },
                    "post_compact": { "type": "boolean", "description": "Детерминированная жадная упаковка после компактификации без LLM (дефолт: false)" }
                }
            }),
        },
        // 6. workspace_read
        McpToolDef {
            name: "workspace_read".to_string(),
            description: "Прочитать файл агента: memory (MEMORY.md) | soul (SOUL.md) | user (USER.md) | history (консолидированная история, jsonl).".to_string(),
            input_schema: serde_json::json!({
                "type": "object",
                "properties": {
                    "file": { "type": "string", "description": "Имя файла (memory|soul|user|history)" }
                },
                "required": ["file"]
            }),
        },
        // 7. workspace_write
        McpToolDef {
            name: "workspace_write".to_string(),
            description: "Перезаписать файл агента (memory|soul|user) с git-коммитом.".to_string(),
            input_schema: serde_json::json!({
                "type": "object",
                "properties": {
                    "file": { "type": "string", "description": "Имя файла (memory|soul|user)" },
                    "content": { "type": "string", "description": "Новое содержимое файла" },
                    "commit_message": { "type": "string", "description": "Сообщение для git-коммита" }
                },
                "required": ["file", "content"]
            }),
        },
        // 8. session_log
        McpToolDef {
            name: "session_log".to_string(),
            description: "Залогировать ход диалога после ответа агента. Пишет событие в daily-лог (пища для дрима) и при переполнении бюджета токенов консолидирует итог в history.jsonl.".to_string(),
            input_schema: serde_json::json!({
                "type": "object",
                "properties": {
                    "user_text": { "type": "string", "description": "Сообщение пользователя" },
                    "assistant_text": { "type": "string", "description": "Ответ ассистента" },
                    "source": { "type": "string", "description": "Источник сессии (дефолт: hermes)" },
                    "author": { "type": "string", "description": "Автор хода (turn_author) — пишется в meta записи (Ф25.2)" },
                    "project_id": { "type": "string", "description": "Идентификатор проекта (опционально)" }
                },
                "required": ["user_text", "assistant_text"]
            }),
        },
        // 9. knowledge_extract
        McpToolDef {
            name: "knowledge_extract".to_string(),
            description: "Извлечь сущности и отношения из текста или файла (txt/md/pdf/docx) в граф знаний. Один из аргументов text/file_path обязателен.".to_string(),
            input_schema: serde_json::json!({
                "type": "object",
                "properties": {
                    "text": { "type": "string", "description": "Текст для анализа" },
                    "file_path": { "type": "string", "description": "Путь к файлу" },
                    "max_chunks": { "type": "integer", "description": "Максимум чанков (дефолт: 200)" },
                    "project_id": { "type": "string", "description": "Идентификатор проекта (опционально)" }
                }
            }),
        },
        // 10. graph_search
        McpToolDef {
            name: "graph_search".to_string(),
            description: "Поиск по графу знаний: узлы и связи (с 1-hop соседями). mode=ppr — Personalized PageRank по графу проекта (multi-hop, dual-seed, веса по типу рёбер). project_id и provenance позволяют точечно фильтровать.".to_string(),
            input_schema: serde_json::json!({
                "type": "object",
                "properties": {
                    "query": { "type": "string", "description": "Поисковый запрос по графу" },
                    "limit": { "type": "integer", "description": "Лимит узлов (дефолт: 10)" },
                    "project_id": { "type": "string", "description": "Идентификатор проекта (опционально)" },
                    "provenance": { "type": "string", "enum": ["ast", "llm", "manual", "all"], "description": "Тип источника связей (дефолт: all)" },
                    "mode": { "type": "string", "enum": ["classic", "ppr"], "description": "classic (дефолт, 1-hop) | ppr (Personalized PageRank, Ф29.2)" }
                },
                "required": ["query"]
            }),
        },
        // 11. graph_reason
        McpToolDef {
            name: "graph_reason".to_string(),
            description: "Ответ по графу знаний с уверенностью и цепочкой рассуждения (KAG). scope=docs|memory|all: memory — PPR-подграф по памяти (Ф33), all — граф знаний + память; без scope — только граф знаний (совместимость).".to_string(),
            input_schema: serde_json::json!({
                "type": "object",
                "properties": {
                    "query": { "type": "string", "description": "Вопрос к графу знаний" },
                    "project_id": { "type": "string", "description": "Идентификатор проекта (опционально)" },
                    "scope": { "type": "string", "enum": ["docs", "memory", "all"], "description": "Область ответа: docs (граф знаний, дефолт) | memory (PPR по памяти) | all (оба)" },
                    "max_tokens": { "type": "integer", "description": "Бюджет токенов для компактного AST-скелета U-PPR с Elbow Cutoff (например, 1024/2048)" }
                },
                "required": ["query"]
            }),
        },
        // 12. graph_stats
        McpToolDef {
            name: "graph_stats".to_string(),
            description: "Статистика графа знаний: узлы, связи, документы, чанки.".to_string(),
            input_schema: serde_json::json!({
                "type": "object",
                "properties": {
                    "project_id": { "type": "string", "description": "Идентификатор проекта (опционально)" }
                }
            }),
        },
        // 13. dream_run
        McpToolDef {
            name: "dream_run".to_string(),
            description: "Запустить дрим: анализ новой истории и правки MEMORY/SOUL/USER с git-коммитом. background=false ждёт завершения.".to_string(),
            input_schema: serde_json::json!({
                "type": "object",
                "properties": {
                    "background": { "type": "boolean", "description": "Запустить в фоновом режиме (дефолт: false)" }
                }
            }),
        },
        // 14. dream_status
        McpToolDef {
            name: "dream_status".to_string(),
            description: "Статус дрима: последний запуск, состояние гейтов автодрима.".to_string(),
            input_schema: serde_json::json!({ "type": "object" }),
        },
        // 15. dream_log
        McpToolDef {
            name: "dream_log".to_string(),
            description: "История dream-коммитов в git-репозитории workspace.".to_string(),
            input_schema: serde_json::json!({
                "type": "object",
                "properties": {
                    "limit": { "type": "integer", "description": "Лимит записей (дефолт: 10)" }
                }
            }),
        },
        // 16. dream_restore
        McpToolDef {
            name: "dream_restore".to_string(),
            description: "Откатить MEMORY/SOUL/USER к состоянию коммита (sha из dream_log).".to_string(),
            input_schema: serde_json::json!({
                "type": "object",
                "properties": {
                    "commit": { "type": "string", "description": "SHA коммита" }
                },
                "required": ["commit"]
            }),
        },
        // 17. omnes_stats
        McpToolDef {
            name: "omnes_stats".to_string(),
            description: "Статистика хранилища: памяти, графа, документов, дримов.".to_string(),
            input_schema: serde_json::json!({ "type": "object" }),
        },
        // 18. omnes_backup
        McpToolDef {
            name: "omnes_backup".to_string(),
            description: "Создать бэкап БД (VACUUM INTO) + workspace в backups/. Ротация 14 копий.".to_string(),
            input_schema: serde_json::json!({ "type": "object" }),
        },
        // 19. session_ingest
        McpToolDef {
            name: "session_ingest".to_string(),
            description: "Массово записать транскрипту сессии (пары user/assistant) в daily-лог — пища для дрима и консолидации. При повторном вызове с тем же session_id добавляются только новые сообщения (дедуп по позиции); роли кроме user/assistant пропускаются.".to_string(),
            input_schema: serde_json::json!({
                "type": "object",
                "properties": {
                    "messages": {
                        "type": "array",
                        "description": "Сообщения сессии: [{role: user|assistant, content: str}]",
                        "items": {
                            "type": "object",
                            "properties": {
                                "role": { "type": "string", "enum": ["user", "assistant"] },
                                "content": { "type": "string" }
                            },
                            "required": ["role", "content"]
                        }
                    },
                    "source": { "type": "string", "description": "Источник (дефолт: hermes; напр. pre_compress)" },
                    "session_id": { "type": "string", "description": "Идентификатор сессии для дедупа (опционально)" },
                    "author": { "type": "string", "description": "Автор хода (turn_author) — пишется в meta записей (Ф25.2)" },
                    "project_id": { "type": "string", "description": "Идентификатор проекта (опционально)" }
                },
                "required": ["messages"]
            }),
        },
        // 20. project_init
        McpToolDef {
            name: "project_init".to_string(),
            description: "Зарегистрировать или обновить проект в памяти OB2H с привязкой к локальному пути кодовой базы.".to_string(),
            input_schema: serde_json::json!({
                "type": "object",
                "properties": {
                    "id": { "type": "string", "description": "Уникальный ID проекта (например 'ob2h', 'my-web-app')" },
                    "name": { "type": "string", "description": "Человекопонятное название проекта" },
                    "path": { "type": "string", "description": "Абсолютный или относительный путь к каталогу репозитория" },
                    "description": { "type": "string", "description": "Краткое описание назначения проекта" },
                    "tech_stack": {
                        "type": "array",
                        "items": { "type": "string" },
                        "description": "Список ключевых технологий (например ['rust', 'sqlite', 'mcp'])"
                    }
                },
                "required": ["id", "name", "path"]
            }),
        },
        // 21. project_scan
        McpToolDef {
            name: "project_scan".to_string(),
            description: "Запустить детерминированное статическое AST-сканирование кодовой базы проекта (без расхода LLM-токенов). Извлекает модули, функции, классы, структуры, таблицы и связи. Скан идёт в фоне: по умолчанию ждём до 45 с (малые проекты успевают полностью); долгий скан не падает по таймауту — ответ скажет running, результат смотри в project_scan_status.".to_string(),
            input_schema: serde_json::json!({
                "type": "object",
                "properties": {
                    "id": { "type": "string", "description": "Идентификатор зарегистрированного проекта" },
                    "path": { "type": "string", "description": "Кастомный путь сканирования (опционально)" },
                    "incremental": { "type": "boolean", "description": "Инкрементальное обновление по SHA256 хэшам (дефолт: true)" },
                    "wait": { "type": "boolean", "description": "Ждать завершения до 45 с (дефолт: true); false — сразу вернуть управление, статус через project_scan_status" }
                },
                "required": ["id"]
            }),
        },
        // 21a. project_scan_status — поллинг фонового скана вместо CLI/логов
        McpToolDef {
            name: "project_scan_status".to_string(),
            description: "Статус AST-скана проекта: идёт ли фоновый job, его результат (files/nodes/edges/embedded) или ошибка, плюс сводка из БД (ast_nodes, god_nodes, pending_embedding, last_scanned). Используй после project_scan, чтобы дождаться завершения долгого скана.".to_string(),
            input_schema: serde_json::json!({
                "type": "object",
                "properties": {
                    "id": { "type": "string", "description": "Идентификатор проекта" }
                },
                "required": ["id"]
            }),
        },
        // 22. project_context
        McpToolDef {
            name: "project_context".to_string(),
            description: "Сформировать сжатый блок <project_context> для промпта агента: архитектурные хабы (God Nodes), релевантные подсистемы под задачу и метаданные.".to_string(),
            input_schema: serde_json::json!({
                "type": "object",
                "properties": {
                    "id": { "type": "string", "description": "Идентификатор проекта" },
                    "query": { "type": "string", "description": "Описание текущей задачи для точечного подбора модулей (опционально)" },
                    "mode": { "type": "string", "enum": ["context", "repo_map"], "description": "Формат: context (дефолт — прежний блок God Nodes/подсистем) или repo_map (карта «файл → символы» под token budget, Ф37)" },
                    "max_tokens": { "type": "integer", "description": "Бюджет repo_map в токенах (дефолт 4096; типовые 2048/4096/8192)" },
                    "with_memory": { "type": "boolean", "description": "repo_map: подмешать high-trust память проекта (Ф40.3, trust/importance ≥ 0.7)" }
                },
                "required": ["id"]
            }),
        },
        // 23. project_graph_search
        McpToolDef {
            name: "project_graph_search".to_string(),
            description: "Гибридный семантический поиск по кодовому графу и символам проекта (естественным языком или точными именами функций/структур).".to_string(),
            input_schema: serde_json::json!({
                "type": "object",
                "properties": {
                    "id": { "type": "string", "description": "Идентификатор проекта" },
                    "query": { "type": "string", "description": "Поисковый запрос (имя структуры/функции или описание естественным языком)" },
                    "limit": { "type": "integer", "description": "Лимит результатов (дефолт: 15)" },
                    "provenance": { "type": "string", "enum": ["ast", "llm", "all"], "description": "Фильтр источника связей (дефолт: all)" },
                    "mode": { "type": "string", "enum": ["hybrid", "text", "vector", "callers", "callees"], "description": "Режим: hybrid (дефолт, RRF k=60), text (лексический), vector (семантический), callers/callees (структурные соседи символа из query, Ф36)" }
                },
                "required": ["id", "query"]
            }),
        },
        // 35. project_call_path (Ф36.1, трек C)
        McpToolDef {
            name: "project_call_path".to_string(),
            description: "Структурные запросы по кодовому графу (Ф36): явная цепочка вызовов/зависимостей от символа к символу (BFS по CALLS/IMPORTS/IMPLEMENTS/DEPENDS_ON); без to_symbol — кто вызывает from (mode=callers) или кого вызывает сам from (mode=callees) на глубину depth.".to_string(),
            input_schema: serde_json::json!({
                "type": "object",
                "properties": {
                    "id": { "type": "string", "description": "Идентификатор проекта (опционально — берётся активный)" },
                    "from_symbol": { "type": "string", "description": "Имя символа или путь файла-источника" },
                    "to_symbol": { "type": "string", "description": "Целевой символ/файл: если задан — ищется явная цепочка from→to" },
                    "depth": { "type": "integer", "description": "Глубина обхода (дефолт: 3, max 12 для пути / 10 для соседей)" },
                    "mode": { "type": "string", "enum": ["callers", "callees"], "description": "Без to_symbol: callers — кто вызывает from, callees — кого вызывает from (дефолт: callees)" },
                    "limit": { "type": "integer", "description": "Лимит соседей (дефолт: 25)" },
                    "format": { "type": "string", "enum": ["markdown", "mermaid"], "description": "Формат вывода: markdown (дефолт) или mermaid (flowchart LR)" }
                },
                "required": ["from_symbol"]
            }),
        },
        // 24. project_report (после вставки project_call_path — №35)
        McpToolDef {
            name: "project_report".to_string(),
            description: "Сгенерировать архитектурный дайджест проекта: ключевые хабы (God Nodes), компоненты, наиболее используемые зависимости.".to_string(),
            input_schema: serde_json::json!({
                "type": "object",
                "properties": {
                    "id": { "type": "string", "description": "Идентификатор проекта" }
                },
                "required": ["id"]
            }),
        },
        // 25. project_impact
        McpToolDef {
            name: "project_impact".to_string(),
            description: "Анализ радиуса изменений (Blast Radius): находит все функции, структуры, классы и файлы, зависящие от целевого символа или файла, и оценивает риск рефакторинга. Учитывает виртуальные вызовы (эвристика, confidence 0.5) и co-change связи (GIT_HISTORY); в ответ включается список затронутых тестов (TESTED_BY) — что прогонять после правки.".to_string(),
            input_schema: serde_json::json!({
                "type": "object",
                "properties": {
                    "symbol_or_path": { "type": "string", "description": "Имя функции, структуры, класса, интерфейса или путь к файлу проекта" },
                    "id": { "type": "string", "description": "Идентификатор проекта (опционально, по умолчанию активный проект)" },
                    "depth": { "type": "integer", "description": "Глубина обхода обратных зависимостей (дефолт: 3, от 1 до 10)" },
                    "min_confidence": { "type": "number", "description": "Порог confidence рёбер 0.0–1.0 (дефолт 0.5: включены эвристики виртуальных вызовов и co-change; 0.7 — только точные RESOLVED/SYNTAX)" }
                },
                "required": ["symbol_or_path"]
            }),
        },
        // 26. memory_feedback (v1.3, Фаза 23; +node_id Mute Node в v2.0 Ф73.6)
        McpToolDef {
            name: "memory_feedback".to_string(),
            description: "Фидбек по записи памяти или узлу графа: корректирует trust (helpful +0.15 | unhelpful −0.2 | outdated −0.3) либо при передаче node_id выполняет Mute Node (trust_score *= 0.3).".to_string(),
            input_schema: serde_json::json!({
                "type": "object",
                "properties": {
                    "key": { "type": "string", "description": "Ключ воспоминания (обязателен без node_id)" },
                    "node_id": { "type": "string", "description": "ID узла графа (graph_nodes.node_id или числовой pk) для Mute Node (trust_score *= 0.3, Ф73.6)" },
                    "verdict": { "type": "string", "enum": ["helpful", "unhelpful", "outdated"], "description": "Вердикт агента по полезности записи" },
                    "note": { "type": "string", "description": "Комментарий (опционально)" }
                },
                "required": ["verdict"]
            }),
        },
        // 27–33. Ralph Knowledge Layer (v1.3, Фазы 26–27; контракт — спека §5)
        McpToolDef {
            name: "ralph_start".to_string(),
            description: "Начать цикл разработки (run): один активный run на (project, feature). Спека дожна жить в openspec/changes/<slug>/ репозитория.".to_string(),
            input_schema: serde_json::json!({
                "type": "object",
                "properties": {
                    "project_id": { "type": "string", "description": "Идентификатор проекта" },
                    "feature_slug": { "type": "string", "description": "Слаг фичи (openspec/changes/<slug>)" },
                    "goal": { "type": "string", "description": "Цель цикла" },
                    "autonomy": { "type": "string", "description": "Уровень автономии (информационно, дефолт L1)" },
                    "max_iterations_per_task": { "type": "integer", "description": "Лимит итераций на задачу (дефолт 5)" },
                    "max_total_iterations": { "type": "integer", "description": "Общий лимит итераций (дефолт 60)" },
                    "budget_tokens": { "type": "integer", "description": "Токенный бюджет (опционально)" }
                },
                "required": ["project_id", "feature_slug", "goal"]
            }),
        },
        McpToolDef {
            name: "ralph_iteration".to_string(),
            description: "Записать итерацию цикла: гипотеза/план/результат/tests_summary → авто-вердикт (только по объективным сигналам тестов, ADR-K4), AST-рескан с дельтой и staleness-pass. Идемпотентно по (run, task, n).".to_string(),
            input_schema: serde_json::json!({
                "type": "object",
                "properties": {
                    "run_id": { "type": "string", "description": "ID цикла" },
                    "task_id": { "type": "string", "description": "ID задачи (T-003 из tasks.md)" },
                    "n": { "type": "integer", "description": "Номер итерации в рамках задачи" },
                    "hypothesis": { "type": "string", "description": "Размышление: почему не работало / как решаем" },
                    "plan": { "type": "string", "description": "JSON: шаги" },
                    "result": { "type": "string", "description": "JSON: итог, ошибки (self_assessment НЕ влияет на вердикт)" },
                    "tests_summary": { "type": "string", "description": "JSON: {passed, failed, fingerprint}" },
                    "ladder_rung": { "type": "string", "description": "Ступень лестницы минимальности (reuse|stdlib|platform|dep|one-line|minimal)" },
                    "git_before": { "type": "string", "description": "SHA до итерации (опционально)" },
                    "git_after": { "type": "string", "description": "SHA после итерации (опционально)" },
                    "findings": {
                        "type": "array",
                        "description": "Findings итерации: [{kind: hypothesis|gotcha|decision|constraint|deferred|doubt_review, content, symbols?: [\"fn:name\"], meta?: {...}}]; deferred = Ponytail-маркер {ceiling, upgrade_trigger}; doubt_review = adversarial-замечание (не меняет auto_verdict, ADR-K4)",
                        "items": { "type": "object", "properties": { "kind": { "type": "string" }, "content": { "type": "string" }, "symbols": { "type": "array", "items": { "type": "string" } }, "meta": { "type": "object" } }, "required": ["kind", "content"] }
                    }
                },
                "required": ["run_id", "task_id", "n"]
            }),
        },
        McpToolDef {
            name: "ralph_verdict".to_string(),
            description: "Сменить вердикт итерации или finding'а (человек/дрим/агент): verified|failed|unconfirmed|overturned|stale.".to_string(),
            input_schema: serde_json::json!({
                "type": "object",
                "properties": {
                    "iteration_id": { "type": "string", "description": "ID итерации (или finding_id)" },
                    "finding_id": { "type": "string", "description": "ID finding'а (или iteration_id)" },
                    "verdict": { "type": "string", "enum": ["verified", "failed", "unconfirmed", "overturned", "stale"] },
                    "verdict_source": { "type": "string", "description": "Кто поставил: auto_tests|auto_verify|human|dream" }
                }
            }),
        },
        McpToolDef {
            name: "ralph_context".to_string(),
            description: "Контекст-пакет на задачу цикла: фрагмент спеки → негативный опыт → reuse-кандидаты из AST-графа → инварианты → god nodes. mode=lite — короче, без архитектурной зоны.".to_string(),
            input_schema: serde_json::json!({
                "type": "object",
                "properties": {
                    "run_id": { "type": "string", "description": "ID цикла" },
                    "task_id": { "type": "string", "description": "ID задачи" },
                    "max_tokens": { "type": "integer", "description": "Бюджет пакета в токенах (дефолт 6000)" },
                    "mode": { "type": "string", "enum": ["lite", "full"], "description": "Режим пакета (дефолт full)" }
                },
                "required": ["run_id", "task_id"]
            }),
        },
        McpToolDef {
            name: "ralph_report".to_string(),
            description: "Сводка цикла(ов): прогресс, вердикты, debt-леджер (deferred/no-trigger), gain-метрики (reuse-hit rate).".to_string(),
            input_schema: serde_json::json!({
                "type": "object",
                "properties": {
                    "run_id": { "type": "string", "description": "ID цикла (опционально — все)" }
                }
            }),
        },
        McpToolDef {
            name: "ast_diff".to_string(),
            description: "Symbol-level дифф кода между итерациями цикла (по AST-дельтам, не git-дифф).".to_string(),
            input_schema: serde_json::json!({
                "type": "object",
                "properties": {
                    "project_id": { "type": "string", "description": "Идентификатор проекта" },
                    "from": { "type": "string", "description": "iteration_id | commit | timestamp" },
                    "to": { "type": "string", "description": "до (опционально, дефолт: сейчас)" }
                },
                "required": ["project_id", "from"]
            }),
        },
        McpToolDef {
            name: "ast_history".to_string(),
            description: "Хронология изменений символа по итерациям цикла.".to_string(),
            input_schema: serde_json::json!({
                "type": "object",
                "properties": {
                    "project_id": { "type": "string", "description": "Идентификатор проекта" },
                    "symbol": { "type": "string", "description": "Имя символа (функция/структура/...)" }
                },
                "required": ["project_id", "symbol"]
            }),
        },
        // 34. memory_merge (v1.4, Фаза 31) — явное подтверждённое слияние
        McpToolDef {
            name: "memory_merge".to_string(),
            description: "Явное подтверждённое слияние почти-дублей памяти: каноническая запись получает union meta / max importance / sum access, остальные — tombstone с meta.merged_into, links перенаправляются. Авто-слияние запрещено — только вызов агента или дрим-вердикт.".to_string(),
            input_schema: serde_json::json!({
                "type": "object",
                "properties": {
                    "keys": {
                        "type": "array",
                        "items": { "type": "string" },
                        "description": "Сливаемые ключи (≥2, все живые)"
                    },
                    "canonical_key": { "type": "string", "description": "Канонический ключ (дефолт: максимум trust/importance)" },
                    "note": { "type": "string", "description": "Причина слияния — попадает в meta обеих сторон" }
                },
                "required": ["keys"]
            }),
        },
        // v1.9: Secrets Vault (Фаза 58)
        McpToolDef {
            name: "secrets_status".to_string(),
            description: "Проверить статус хранилища секретов (Secrets Vault): инициализировано ли, заблокировано или разблокировано, оставшееся время TTL и список известных имен секретов без их значений.".to_string(),
            input_schema: serde_json::json!({
                "type": "object",
                "properties": {}
            }),
        },
        McpToolDef {
            name: "secrets_set".to_string(),
            description: "Сохранить или обновить зашифрованный секрет (пароль, токен, API-ключ). Требует разблокированного хранилища ('ob2h secrets unlock'). name: идентификатор [A-Za-z0-9._-], value: значение секрета (до 64 КБ), hint: краткое человекочитаемое описание назначения секрета.".to_string(),
            input_schema: serde_json::json!({
                "type": "object",
                "properties": {
                    "name": { "type": "string", "description": "Имя секрета [A-Za-z0-9._-]" },
                    "value": { "type": "string", "description": "Секретное значение (до 64 КБ)" },
                    "hint": { "type": "string", "description": "Несекретное пояснение или подсказка (опционально)" }
                },
                "required": ["name", "value"]
            }),
        },
        McpToolDef {
            name: "secrets_get".to_string(),
            description: "Расшифровать и получить значение секрета по имени. Требует разблокированного хранилища ('ob2h secrets unlock'). Никогда не вызывается автоматически — только по прямому указанию пользователя.".to_string(),
            input_schema: serde_json::json!({
                "type": "object",
                "properties": {
                    "name": { "type": "string", "description": "Имя запрашиваемого секрета" }
                },
                "required": ["name"]
            }),
        },
        McpToolDef {
            name: "secrets_delete".to_string(),
            description: "Удалить секрет из зашифрованного хранилища по имени. Требует разблокированного хранилища.".to_string(),
            input_schema: serde_json::json!({
                "type": "object",
                "properties": {
                    "name": { "type": "string", "description": "Имя удаляемого секрета" }
                },
                "required": ["name"]
            }),
        },
        McpToolDef {
            name: "secrets_lock".to_string(),
            description: "Немедленно заблокировать хранилище секретов и затереть мастер-ключ из оперативной памяти процесса.".to_string(),
            input_schema: serde_json::json!({
                "type": "object",
                "properties": {}
            }),
        },
        // v1.9.9: уроки (Фаза 64) — процедурный опыт с confidence/reinforce/decay
        McpToolDef {
            name: "lesson_save".to_string(),
            description: "Сохранить урок (что сработало, чего избегать, когда применимо). Повторное сохранение того же контента укрепляет существующий урок: confidence растёт, дубль не создаётся.".to_string(),
            input_schema: serde_json::json!({
                "type": "object",
                "properties": {
                    "content": { "type": "string", "description": "Текст урока (что делать / чего избегать / когда применимо)" },
                    "context": { "type": "string", "description": "Когда/где урок применим (опционально)" },
                    "confidence": { "type": "number", "description": "Начальная уверенность 0.0–1.0 (дефолт 0.5)" },
                    "project": { "type": "string", "description": "Проект урока (опционально)" },
                    "tags": { "type": "array", "items": { "type": "string" }, "description": "Метки (опционально)" },
                    "source": { "type": "string", "enum": ["manual", "consolidation", "recap", "dream"], "description": "Источник урока (дефолт manual)" }
                },
                "required": ["content"]
            }),
        },
        McpToolDef {
            name: "lesson_recall".to_string(),
            description: "Поиск уроков: FTS × confidence × recency. Вызывать перед решениями, чтобы не повторять известные ошибки и не изобретать заново.".to_string(),
            input_schema: serde_json::json!({
                "type": "object",
                "properties": {
                    "query": { "type": "string", "description": "Поисковый запрос" },
                    "project": { "type": "string", "description": "Фильтр по проекту (опционально)" },
                    "min_confidence": { "type": "number", "description": "Минимальная уверенность (дефолт 0.1)" },
                    "limit": { "type": "integer", "description": "Максимум результатов (дефолт 10, макс 100)" }
                },
                "required": ["query"]
            }),
        },
        McpToolDef {
            name: "lesson_list".to_string(),
            description: "Список уроков, отсортированный по уверенности (tombstones скрыты). Для обзора процедурного опыта по проекту или источнику.".to_string(),
            input_schema: serde_json::json!({
                "type": "object",
                "properties": {
                    "project": { "type": "string", "description": "Фильтр по проекту (опционально)" },
                    "source": { "type": "string", "description": "Фильтр по источнику: manual|consolidation|recap|dream (опционально)" },
                    "min_confidence": { "type": "number", "description": "Минимальная уверенность (дефолт 0)" },
                    "limit": { "type": "integer", "description": "Максимум результатов (дефолт 50, макс 200)" }
                }
            }),
        },
        McpToolDef {
            name: "lesson_delete".to_string(),
            description: "Мягко удалить урок (tombstone, ADR-11: только по явной команде; запись остаётся в БД до maintenance). Используйте lesson_save того же контента, чтобы укрепить, а не удалять.".to_string(),
            input_schema: serde_json::json!({
                "type": "object",
                "properties": {
                    "lesson_id": { "type": "string", "description": "ID урока (lsn_…)" }
                },
                "required": ["lesson_id"]
            }),
        },
        // v1.9.9: слоты рабочего контекста (Фаза 65) — budgeted-буферы агента
        McpToolDef {
            name: "slot_list".to_string(),
            description: "Список слотов (project-слоты затеняют global с тем же label). Слоты — редактируемые агентом единицы рабочего контекста с жёстким лимитом размера; pinned-слоты инъектируются в каждый ход блоком <agent_slots>.".to_string(),
            input_schema: serde_json::json!({
                "type": "object",
                "properties": {
                    "project": { "type": "string", "description": "Проект (дефолт: активный проект сессии)" }
                }
            }),
        },
        McpToolDef {
            name: "slot_get".to_string(),
            description: "Прочитать слот по label (project-слот затеняет global).".to_string(),
            input_schema: serde_json::json!({
                "type": "object",
                "properties": {
                    "label": { "type": "string", "description": "Имя слота (lowercase, [a-z0-9_], начинается с буквы)" },
                    "project": { "type": "string", "description": "Проект (дефолт: активный проект сессии)" }
                },
                "required": ["label"]
            }),
        },
        McpToolDef {
            name: "slot_create".to_string(),
            description: "Создать слот. Дубликат label в том же скоупе запрещён; содержимое не должно превышать size_limit.".to_string(),
            input_schema: serde_json::json!({
                "type": "object",
                "properties": {
                    "label": { "type": "string", "description": "Имя слота (lowercase, [a-z0-9_], начинается с буквы)" },
                    "content": { "type": "string", "description": "Начальное содержимое (дефолт: пусто)" },
                    "size_limit": { "type": "integer", "description": "Максимум символов (дефолт 2000, потолок 20000)" },
                    "description": { "type": "string", "description": "Назначение слота" },
                    "pinned": { "type": "boolean", "description": "Инъектировать в контекст (дефолт true)" },
                    "scope": { "type": "string", "enum": ["project", "global"], "description": "Скоуп (дефолт project)" },
                    "project": { "type": "string", "description": "Проект для scope=project (дефолт: активный проект сессии)" }
                },
                "required": ["label"]
            }),
        },
        McpToolDef {
            name: "slot_append".to_string(),
            description: "Дописать текст в слот. При переполнении size_limit — отказ с текущим размером; сначала скомпактируйте через slot_replace.".to_string(),
            input_schema: serde_json::json!({
                "type": "object",
                "properties": {
                    "label": { "type": "string", "description": "Имя слота" },
                    "text": { "type": "string", "description": "Добавляемый текст" },
                    "project": { "type": "string", "description": "Проект (дефолт: активный проект сессии)" }
                },
                "required": ["label", "text"]
            }),
        },
        McpToolDef {
            name: "slot_replace".to_string(),
            description: "Заменить содержимое слота целиком (компактизация). Лимит size_limit соблюдается.".to_string(),
            input_schema: serde_json::json!({
                "type": "object",
                "properties": {
                    "label": { "type": "string", "description": "Имя слота" },
                    "content": { "type": "string", "description": "Новое полное содержимое" },
                    "project": { "type": "string", "description": "Проект (дефолт: активный проект сессии)" }
                },
                "required": ["label", "content"]
            }),
        },
        McpToolDef {
            name: "slot_delete".to_string(),
            description: "Удалить слот (read_only-слоты защищены).".to_string(),
            input_schema: serde_json::json!({
                "type": "object",
                "properties": {
                    "label": { "type": "string", "description": "Имя слота" },
                    "project": { "type": "string", "description": "Проект (дефолт: активный проект сессии)" }
                },
                "required": ["label"]
            }),
        },
        // v1.9.9: хронология и рекап (Фаза 66)
        McpToolDef {
            name: "memory_timeline".to_string(),
            description: "Хронология ходов из daily-логов: окно записей до/после якоря (ISO-дата или подстрока) либо стабильная пагинация по UTC epoch-ms курсору after_ms + limit (возвращает next_after_ms для следующей страницы, устойчиво к pc↔vps синхронизации).".to_string(),
            input_schema: serde_json::json!({
                "type": "object",
                "properties": {
                    "anchor": { "type": "string", "description": "ISO-дата/дата-время или текст-подстрока (опционально)" },
                    "before": { "type": "integer", "description": "Записей до якоря (дефолт 5, макс 50)" },
                    "after": { "type": "integer", "description": "Записей после якоря (дефолт 5, макс 50)" },
                    "after_ms": { "type": "integer", "description": "UTC epoch-ms курсор: вернуть записи строго с ts_ms > after_ms (стабильная пагинация)" },
                    "limit": { "type": "integer", "description": "Размер страницы для режима after_ms (дефолт 10, макс 50)" }
                }
            }),
        },
        McpToolDef {
            name: "session_recap".to_string(),
            description: "Дайджест сессии (LLM) с инкрементальным курсором: повторный вызов на неизменённой сессии отдаёт кэш без LLM-вызова; растущая сессия до-суммаризуется по хвосту. save=true → итог сохраняется в память (category=recap, meta.source_ids — ссылки на daily-записи для провенанса).".to_string(),
            input_schema: serde_json::json!({
                "type": "object",
                "properties": {
                    "session_id": { "type": "string", "description": "ID сессии (дефолт: последняя сессия в логах)" },
                    "save": { "type": "boolean", "description": "Сохранить итог в долгосрочную память (дефолт false)" }
                }
            }),
        },
        // v1.9.9: провенанс фактов (Фаза 67)
        McpToolDef {
            name: "memory_verify".to_string(),
            description: "Провенанс факта: трассировка от записи памяти к исходным наблюдениям daily-логов (по meta.source_ids либо session_id) с цитатами и счётчиком. Tombstone-записи верифицируются тоже; отсутствие метаданных — честный provenance: none.".to_string(),
            input_schema: serde_json::json!({
                "type": "object",
                "properties": {
                    "memory_id": { "type": "string", "description": "Числовой id записи или key из memory_save" }
                },
                "required": ["memory_id"]
            }),
        },
        // v1.9.9: аудит-леджер (Фаза 68)
        McpToolDef {
            name: "memory_audit".to_string(),
            description: "Просмотр аудит-леджера: последние операции над памятью/слотами/уроками/секретами (actor, action, targets, details). Значения секретов в леджере не хранятся — только имена.".to_string(),
            input_schema: serde_json::json!({
                "type": "object",
                "properties": {
                    "operation": { "type": "string", "description": "Фильтр по action (memory_forget, secrets_get, slot_append, …) (опционально)" },
                    "limit": { "type": "integer", "description": "Максимум записей (дефолт 50, макс 200)" }
                }
            }),
        },
        // v1.9.9: окно просмотра (Фаза 72)
        McpToolDef {
            name: "viewer_open".to_string(),
            description: "Открыть локальное окно просмотра хранилища (память/граф/сессии/уроки/слоты/статистика/секреты). Окно — отдельный detached-процесс, переживает завершение MCP-сессии; повторный вызов при живом окне → already_running. Сборка без feature gui → честная ошибка с подсказкой (CLI: ob2h viewer).".to_string(),
            input_schema: serde_json::json!({
                "type": "object",
                "properties": {}
            }),
        },
        // v2.0.0: HITL-сверка конфликтов (Фаза 74.5)
        McpToolDef {
            name: "knowledge_reconcile".to_string(),
            description: "Сверка и разрешение конфликтов знаний (TemporalSupersession, UserCorrection, ContextualCoexistence). По умолчанию apply=false возвращает отчёт предпросмотра для важных сущностей (HITL).".to_string(),
            input_schema: serde_json::json!({
                "type": "object",
                "properties": {
                    "project_id": { "type": "string", "description": "Идентификатор проекта (опционально)" },
                    "min_importance": { "type": "number", "description": "Минимальная важность сущностей (дефолт: 0.6)" },
                    "apply": { "type": "boolean", "description": "Применить изменения в БД (дефолт: false — только предпросмотр)" },
                    "online": { "type": "boolean", "description": "Использовать LLM (дефолт: false — быстрые offline-эвристики)" }
                }
            }),
        },
        // v2.1.0: живое чтение секции Markdown с диска (Фаза 81.1)
        McpToolDef {
            name: "doc_section".to_string(),
            description: "Живое чтение секции Markdown-документа проекта по заголовку (с диска, без дублирования тела в SQLite). Уважает YAML frontmatter и code fences, проверяет path confinement внутри корня проекта и редактирует секреты.".to_string(),
            input_schema: serde_json::json!({
                "type": "object",
                "properties": {
                    "path": { "type": "string", "description": "Относительный путь к Markdown-файлу внутри корня проекта" },
                    "heading": { "type": "string", "description": "Заголовок секции (точное, без учёта регистра или подстрока; можно с # или без)" },
                    "id": { "type": "string", "description": "Идентификатор проекта (опционально, по умолчанию активный проект)" }
                },
                "required": ["path", "heading"]
            }),
        },
        // v2.1.0: агрегированный PR blast-radius по git diff (Фаза 81.2)
        McpToolDef {
            name: "project_pr_impact".to_string(),
            description: "Единый PR blast-radius отчёт по git diff (base_ref..head_ref): агрегирует затронутые символы, обязательные тесты (TESTED_BY), забытые парные файлы (CO_CHANGES_WITH вне diff) и Rationale-обоснования. При format=mermaid добавляет диаграмму flowchart LR.".to_string(),
            input_schema: serde_json::json!({
                "type": "object",
                "properties": {
                    "id": { "type": "string", "description": "Идентификатор проекта (опционально, по умолчанию активный проект)" },
                    "base_ref": { "type": "string", "description": "Базовый git-ref (например, main, HEAD~1 или SHA)" },
                    "head_ref": { "type": "string", "description": "Целевой git-ref (дефолт: HEAD)" },
                    "min_confidence": { "type": "number", "description": "Порог confidence рёбер 0.0–1.0 (дефолт: 0.5)" },
                    "format": { "type": "string", "enum": ["markdown", "mermaid"], "description": "Формат вывода: markdown (дефолт) или mermaid (добавляет блок flowchart LR)" }
                },
                "required": ["base_ref"]
            }),
        },
    ]
}
