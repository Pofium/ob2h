//! Сервис управления проектами и проектной памятью (Фаза 10, Фаза 11).

pub mod ast;
pub mod ast_backend;
pub mod ast_golden;
pub mod blob_cache;
pub mod chunker;
pub mod cochange;
pub mod doc_section;
pub mod hooks;
pub mod scanjob;
pub mod watcher;

use chrono::Utc;
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use tracing::info;

use crate::db::models::ProjectRecord;
pub use ast::{AstCodeExtractor, AstScanResult};
pub use hooks::install_git_hooks;
pub use scanjob::{ScanJob, ScanJobManager, ScanJobResult, ScanJobStatus};
pub use watcher::ProjectWatcher;

/// Версия логики AST-экстрактора. Меняется, когда правки экстрактора делают
/// старые узлы/рёбра неверными (как Ф41 — резолв квалифицированных вызовов
/// 71.4, методы классов TS 71.7, виртуальные вызовы 71.6 — новые рёбра CALLS).
/// Хранится в `kv` на каждый проект: при несовпадении инкрементальный скан
/// автоматически становится полным.
pub const AST_EXTRACTOR_VERSION: &str = "47";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProjectStats {
    pub project_id: String,
    pub name: String,
    pub root_path: String,
    pub total_nodes: usize,
    pub ast_nodes: usize,
    pub total_edges: usize,
    pub god_nodes: usize,
    pub last_scanned_at: Option<String>,
}

#[derive(Clone)]
pub struct ProjectService {
    conn: Arc<Mutex<Connection>>,
    /// Ф70.2: диспетчер бэкендов AST (regex / tree-sitter) вместо прямого экстрактора.
    ast_dispatcher: Arc<crate::project::ast_backend::AstParserDispatcher>,
    embedder: Option<Arc<dyn crate::embedding::EmbeddingProvider>>,
}

type RawNodeTuple = (
    i64,
    String,
    String,
    Option<String>,
    Option<String>,
    Option<i64>,
    Option<i64>,
);

impl ProjectService {
    pub fn new(conn: Arc<Mutex<Connection>>) -> Self {
        Self::new_with_embedder(conn, None)
    }

    pub fn new_with_embedder(
        conn: Arc<Mutex<Connection>>,
        embedder: Option<Arc<dyn crate::embedding::EmbeddingProvider>>,
    ) -> Self {
        Self {
            conn,
            ast_dispatcher: Arc::new(crate::project::ast_backend::AstParserDispatcher::new()),
            embedder,
        }
    }

    pub fn with_embedder(mut self, embedder: Arc<dyn crate::embedding::EmbeddingProvider>) -> Self {
        self.embedder = Some(embedder);
        self
    }

    /// Батчевая генерация эмбеддингов для узлов графа проекта без векторов
    pub async fn embed_unembedded_nodes(&self, project_id: &str) -> anyhow::Result<usize> {
        let embedder = match &self.embedder {
            Some(e) => e.clone(),
            None => return Ok(0),
        };

        let (root_path, nodes): (Option<PathBuf>, Vec<RawNodeTuple>) = {
            let conn = self.conn.lock().unwrap();
            let root: Option<String> = conn
                .query_row(
                    "SELECT root_path FROM projects WHERE id = ?1",
                    params![project_id],
                    |r| r.get(0),
                )
                .optional()?;
            let mut stmt = conn.prepare(
                r#"
                SELECT id, node_type, label, file_path, description, line_start, line_end
                FROM graph_nodes
                WHERE project_id = ?1
                  AND embedding IS NULL
                  AND (deleted_at IS NULL OR deleted_at = '')
                LIMIT 500
                "#,
            )?;
            let rows = stmt.query_map(params![project_id], |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, Option<String>>(3)?,
                    r.get::<_, Option<String>>(4)?,
                    r.get::<_, Option<i64>>(5)?,
                    r.get::<_, Option<i64>>(6)?,
                ))
            })?;
            let mut res = Vec::new();
            for r in rows {
                res.push(r?);
            }
            (root.map(PathBuf::from), res)
        };

        if nodes.is_empty() {
            return Ok(0);
        }

        // Ф70.15 / Ф72.2a: генерированные stub-файлы не векторизуем (иначе раздувают индекс).
        let (stub_nodes, embed_nodes): (Vec<_>, Vec<_>) = nodes.into_iter().partition(|(_, _, _, fpath, _, _, _)| {
            fpath
                .as_deref()
                .map(crate::project::ast_backend::is_generated_stub)
                .unwrap_or(false)
        });
        if !stub_nodes.is_empty() {
            let mut conn = self.conn.lock().unwrap();
            let tx = conn.transaction()?;
            for (pk, _, _, _, _, _, _) in &stub_nodes {
                tx.execute(
                    "UPDATE graph_nodes SET embedding = X'' WHERE id = ?1",
                    params![pk],
                )?;
            }
            tx.commit()?;
        }
        if embed_nodes.is_empty() {
            return Ok(0);
        }

        let mut total_embedded = 0;
        for chunk in embed_nodes.chunks(32) {
            let texts: Vec<String> = chunk
                .iter()
                .map(|(_, ntype, label, fpath, desc, ls, le)| {
                    chunker::extract_node_span_chunk(
                        root_path.as_deref(),
                        fpath.as_deref(),
                        ntype,
                        label,
                        desc.as_deref(),
                        *ls,
                        *le,
                    )
                })
                .collect();

            let vecs = embedder.embed_documents(&texts).await?;
            {
                let mut conn = self.conn.lock().unwrap();
                let means = crate::vector::bq::load_or_compute_means(&conn, "graph_nodes", embedder.dim());
                let tx = conn.transaction()?;
                for ((pk, _, _, _, _, _, _), vec) in chunk.iter().zip(vecs.iter()) {
                    let blob = crate::vector::similarity::serialize_q(vec);
                    let bq = crate::vector::bq::quantize_mean_centered(vec, means.as_deref());
                    tx.execute(
                        "UPDATE graph_nodes SET embedding = ?1, bq_mask = ?2 WHERE id = ?3",
                        params![blob, bq, pk],
                    )?;
                }
                tx.commit()?;
                if crate::vector::vec0::enabled() {
                    let items: Vec<(i64, &[f32])> = chunk
                        .iter()
                        .zip(vecs.iter())
                        .map(|((pk, ..), v)| (*pk, v.as_slice()))
                        .collect();
                    let _ = crate::vector::vec0::upsert_nodes_batch(
                        &mut conn,
                        &items,
                        embedder.dim(),
                        crate::vector::vec0::mode(),
                    );
                }
            }
            total_embedded += chunk.len();
        }

        if total_embedded > 0 {
            info!(
                "ProjectService: векторизовано {} узлов кода проекта '{}'",
                total_embedded, project_id
            );
        }
        Ok(total_embedded)
    }

    /// Сколько ast-узлов проекта ещё без эмбеддинга (для project_scan_status).
    pub fn pending_embeddings(&self, project_id: &str) -> anyhow::Result<i64> {
        let conn = self.conn.lock().unwrap();
        let n: i64 = conn.query_row(
            r#"
            SELECT COUNT(*) FROM graph_nodes
            WHERE project_id = ?1
              AND provenance = 'SYNTAX'
              AND embedding IS NULL
              AND (deleted_at IS NULL OR deleted_at = '')
            "#,
            params![project_id],
            |r| r.get(0),
        )?;
        Ok(n)
    }

    /// Регистрирует новый проект или обновляет существующий.
    pub fn register_project(
        &self,
        id: &str,
        name: &str,
        root_path: &str,
        description: Option<&str>,
        tech_stack: Option<&[String]>,
    ) -> anyhow::Result<ProjectRecord> {
        let conn = self.conn.lock().unwrap();
        let now = Utc::now().to_rfc3339();
        let abs_path = std::fs::canonicalize(root_path)
            .unwrap_or_else(|_| PathBuf::from(root_path))
            .to_string_lossy()
            .replace('\\', "/");

        let tech_stack_json = tech_stack.map(|ts| serde_json::to_string(ts).unwrap_or_default());

        conn.execute(
            r#"
            INSERT INTO projects (id, name, root_path, description, tech_stack, created_at, updated_at)
            VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
            ON CONFLICT(id) DO UPDATE SET
                name = excluded.name,
                root_path = excluded.root_path,
                description = COALESCE(excluded.description, projects.description),
                tech_stack = COALESCE(excluded.tech_stack, projects.tech_stack),
                updated_at = excluded.updated_at
            "#,
            params![id, name, abs_path, description, tech_stack_json, now, now],
        )?;

        let project = ProjectRecord {
            id: id.to_string(),
            name: name.to_string(),
            root_path: abs_path,
            description: description.map(|s| s.to_string()),
            tech_stack: tech_stack_json,
            active_branch: None,
            last_scanned_at: None,
            created_at: now.clone(),
            updated_at: now,
        };

        info!(
            "Зарегистрирован проект '{}' ({}) по пути: {}",
            name, id, project.root_path
        );
        Ok(project)
    }

    /// Получить проект по ID.
    pub fn get_project(&self, id: &str) -> anyhow::Result<Option<ProjectRecord>> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT id, name, root_path, description, tech_stack, active_branch, last_scanned_at, created_at, updated_at FROM projects WHERE id = ?1"
        )?;

        let mut rows = stmt.query(params![id])?;
        if let Some(row) = rows.next()? {
            Ok(Some(ProjectRecord {
                id: row.get(0)?,
                name: row.get(1)?,
                root_path: row.get(2)?,
                description: row.get(3)?,
                tech_stack: row.get(4)?,
                active_branch: row.get(5)?,
                last_scanned_at: row.get(6)?,
                created_at: row.get(7)?,
                updated_at: row.get(8)?,
            }))
        } else {
            Ok(None)
        }
    }

    /// Список всех зарегистрированных проектов.
    pub fn list_projects(&self) -> anyhow::Result<Vec<ProjectRecord>> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT id, name, root_path, description, tech_stack, active_branch, last_scanned_at, created_at, updated_at FROM projects ORDER BY updated_at DESC"
        )?;

        let rows = stmt.query_map([], |row| {
            Ok(ProjectRecord {
                id: row.get(0)?,
                name: row.get(1)?,
                root_path: row.get(2)?,
                description: row.get(3)?,
                tech_stack: row.get(4)?,
                active_branch: row.get(5)?,
                last_scanned_at: row.get(6)?,
                created_at: row.get(7)?,
                updated_at: row.get(8)?,
            })
        })?;

        let mut res = Vec::new();
        for r in rows {
            res.push(r?);
        }
        Ok(res)
    }

    /// Автоматическое определение проекта по рабочей директории.
    pub fn detect_project_by_path(
        &self,
        current_dir: &str,
    ) -> anyhow::Result<Option<ProjectRecord>> {
        let norm_curr = PathBuf::from(current_dir);
        let abs_current = std::fs::canonicalize(&norm_curr).unwrap_or(norm_curr);

        let projects = self.list_projects()?;
        let mut matches: Vec<ProjectRecord> = projects
            .into_iter()
            .filter(|p| {
                let p_root = PathBuf::from(&p.root_path);
                let canon_p_root = std::fs::canonicalize(&p_root).unwrap_or(p_root);

                if abs_current.starts_with(&canon_p_root) {
                    return true;
                }

                // Фоллбэк без UNC-префикса для Windows и mock-путей
                let curr_str = abs_current.to_string_lossy().replace('\\', "/");
                let root_str = canon_p_root.to_string_lossy().replace('\\', "/");
                let clean_curr = curr_str.trim_start_matches("//?/").trim_start_matches(r"\\?\\");
                let clean_root = root_str.trim_start_matches("//?/").trim_start_matches(r"\\?\\");
                let p_curr = std::path::Path::new(clean_curr);
                let p_root = std::path::Path::new(clean_root);

                p_curr.starts_with(p_root)
            })
            .collect();

        matches.sort_by(|a, b| b.root_path.len().cmp(&a.root_path.len()));
        Ok(matches.into_iter().next())
    }

    /// Возвращает мапу известных файлов проекта rel_path -> sha256.
    pub fn get_known_files(
        &self,
        project_id: &str,
    ) -> anyhow::Result<std::collections::HashMap<String, String>> {
        let conn = self.conn.lock().unwrap();
        let mut stmt =
            conn.prepare("SELECT rel_path, sha256 FROM project_files WHERE project_id = ?1")?;
        let rows = stmt.query_map(params![project_id], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
        })?;
        let mut map = std::collections::HashMap::new();
        for r in rows {
            let (p, h) = r?;
            map.insert(p, h);
        }
        Ok(map)
    }

    /// Автоматически определяет проект по рабочей директории или регистрирует его "на лету" (Zero-Config).
    pub fn auto_register_or_detect(&self, start_dir: &Path) -> anyhow::Result<ProjectRecord> {
        let root = find_project_root(start_dir);
        let abs_root = std::fs::canonicalize(&root)
            .unwrap_or(root.clone())
            .to_string_lossy()
            .replace('\\', "/");

        // 1. Проверяем, существует ли уже проект с таким root_path
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT id, name, root_path, description, tech_stack, active_branch, last_scanned_at, created_at, updated_at FROM projects WHERE root_path = ?1"
        )?;
        let mut rows = stmt.query(params![abs_root])?;
        if let Some(row) = rows.next()? {
            return Ok(ProjectRecord {
                id: row.get(0)?,
                name: row.get(1)?,
                root_path: row.get(2)?,
                description: row.get(3)?,
                tech_stack: row.get(4)?,
                active_branch: row.get(5)?,
                last_scanned_at: row.get(6)?,
                created_at: row.get(7)?,
                updated_at: row.get(8)?,
            });
        }
        drop(rows);
        drop(stmt);
        drop(conn);

        // 2. Не найден - извлекаем метаданные и регистрируем
        let (name, tech_stack, description) = detect_manifest_metadata(&root);

        // Генерируем уникальный slug для ID
        let mut slug = name
            .to_lowercase()
            .chars()
            .map(|c| {
                if c.is_alphanumeric() || c == '_' || c == '-' {
                    c
                } else {
                    '-'
                }
            })
            .collect::<String>();
        while slug.contains("--") {
            slug = slug.replace("--", "-");
        }
        let slug = slug.trim_matches('-').to_string();
        let base_id = if slug.is_empty() {
            "project".to_string()
        } else {
            slug
        };
        let mut project_id = base_id.clone();
        let mut counter = 1;
        while self.get_project(&project_id)?.is_some() {
            project_id = format!("{}-{}", base_id, counter);
            counter += 1;
        }

        let mut project = self.register_project(
            &project_id,
            &name,
            &abs_root,
            description.as_deref(),
            Some(&tech_stack),
        )?;

        // Детектируем активную ветку git, если есть
        let head_file = root.join(".git").join("HEAD");
        if head_file.exists() {
            if let Ok(head_content) = std::fs::read_to_string(&head_file) {
                let branch = head_content
                    .trim()
                    .trim_start_matches("ref: refs/heads/")
                    .to_string();
                if !branch.is_empty() {
                    let conn = self.conn.lock().unwrap();
                    let _ = conn.execute(
                        "UPDATE projects SET active_branch = ?1 WHERE id = ?2",
                        params![branch, project.id],
                    );
                    project.active_branch = Some(branch);
                }
            }
        }

        info!(
            "Zero-Config: автоматически зарегистрирован проект '{}' ({}) по пути {}",
            name, project.id, abs_root
        );
        Ok(project)
    }

    /// Сканирует кодовую базу проекта через AST и обновляет граф знаний.
    pub fn scan_project(
        &self,
        project_id: &str,
        custom_path: Option<&str>,
        incremental: bool,
    ) -> anyhow::Result<AstScanResult> {
        self.scan_project_with_force(project_id, custom_path, incremental, false)
    }

    /// Ф80.2: скан проекта с опциональным флагом `force` (отключает shrink guard
    /// при намеренном удалении семантических узлов).
    pub fn scan_project_with_force(
        &self,
        project_id: &str,
        custom_path: Option<&str>,
        mut incremental: bool,
        force: bool,
    ) -> anyhow::Result<AstScanResult> {
        let span = tracing::info_span!("parse", project_id = %project_id, incremental, force);
        let _enter = span.enter();
        let parse_started = std::time::Instant::now();
        let res = self.scan_project_inner(project_id, custom_path, &mut incremental, force);
        crate::graph::telemetry::stage_metrics::record_us(
            "parse",
            parse_started.elapsed().as_micros() as u64,
        );
        res
    }

    fn scan_project_inner(
        &self,
        project_id: &str,
        custom_path: Option<&str>,
        incremental_ref: &mut bool,
        force: bool,
    ) -> anyhow::Result<AstScanResult> {
        let mut incremental = *incremental_ref;
        let project = self
            .get_project(project_id)?
            .ok_or_else(|| anyhow::anyhow!("Проект с ID '{}' не найден", project_id))?;

        let scan_path = custom_path.unwrap_or(&project.root_path);
        let path_obj = Path::new(scan_path);

        if !path_obj.exists() {
            return Err(anyhow::anyhow!(
                "Путь к проекту не существует: {}",
                scan_path
            ));
        }

        info!(
            "Начало AST-сканирования проекта '{}' (incremental={}) по пути: {}",
            project_id, incremental, scan_path
        );

        // Смена версии экстрактора делает инкрементальные узлы устаревшими →
        // один раз принудительно пересканируем проект целиком.
        let version_key = format!("ast_extractor_version:{project_id}");
        if incremental {
            let stored: Option<String> = {
                let conn = self.conn.lock().unwrap();
                conn.query_row(
                    "SELECT value FROM kv WHERE key = ?1",
                    params![version_key],
                    |row| row.get(0),
                )
                .optional()?
            };
            if stored.as_deref() != Some(AST_EXTRACTOR_VERSION) {
                info!(
                    "Версия AST-экстрактора изменилась ({:?} → {}); полный рескан проекта '{}'",
                    stored, AST_EXTRACTOR_VERSION, project_id
                );
                incremental = false;
            }
        }

        let known_hashes = if incremental {
            self.get_known_files(project_id)?
        } else {
            std::collections::HashMap::new()
        };

        let mut restore_cb = |rel_path: &str, bytes: &[u8], out: &mut AstScanResult| -> bool {
            let conn = self.conn.lock().unwrap();
            crate::project::blob_cache::try_restore_ast(
                &conn,
                rel_path,
                bytes,
                AST_EXTRACTOR_VERSION,
                out,
            )
        };
        let mut scan_res = self.ast_dispatcher.scan_directory_with_cache(
            path_obj,
            if incremental {
                Some(&known_hashes)
            } else {
                None
            },
            Some(&mut restore_cb),
        );
        let now = Utc::now().to_rfc3339();

        // Поиск удалённых файлов
        let deleted_files: Vec<String> = if incremental {
            known_hashes
                .keys()
                .filter(|k| !scan_res.file_hashes.contains_key(*k))
                .cloned()
                .collect()
        } else {
            Vec::new()
        };

        // Для инкрементального сканирования подгружаем существующие символы и ast_refs
        // из неизменённых файлов, чтобы не терять межфайловые связи при резолве.
        if incremental && (!scan_res.file_meta.is_empty() || !deleted_files.is_empty()) {
            let conn = self.conn.lock().unwrap();
            // Подгружаем символы неизменённых файлов
            let mut stmt = conn.prepare(
                "SELECT node_id, label, node_type, description, file_path, line_start, line_end                  FROM graph_nodes WHERE project_id = ?1 AND provenance = 'SYNTAX'"
            )?;
            let rows = stmt.query_map(params![project_id], |r| {
                Ok(crate::project::ast::AstNode {
                    node_id: r.get(0)?,
                    label: r.get(1)?,
                    node_type: r.get(2)?,
                    description: r.get(3)?,
                    file_path: r.get(4)?,
                    line_start: r.get::<_, i64>(5)? as usize,
                    line_end: r.get::<_, i64>(6)? as usize,
                })
            })?;
            for row in rows.flatten() {
                if !scan_res.file_meta.contains_key(&row.file_path) && !deleted_files.contains(&row.file_path) {
                    scan_res.nodes.push(row);
                }
            }

            // Подгружаем сохранённые ast_refs (вызовы и импорты) для неизменённых файлов
            let mut stmt_refs = conn.prepare(
                "SELECT rel_path, line, kind, name, module, item, alias FROM ast_refs WHERE project_id = ?1"
            )?;
            let ref_rows = stmt_refs.query_map(params![project_id], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, i64>(1)? as usize,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, Option<String>>(4)?,
                    r.get::<_, Option<String>>(5)?,
                    r.get::<_, Option<String>>(6)?,
                ))
            })?;
            for r in ref_rows.flatten() {
                let (rel_path, line, kind, name, module, item, alias) = r;
                if !scan_res.file_meta.contains_key(&rel_path) && !deleted_files.contains(&rel_path) {
                    if kind == "call" {
                        scan_res.call_sites.push(crate::project::ast::CallSite {
                            rel_path,
                            line,
                            name,
                            // 71.4: qualifier вызова хранится в колонке module
                            qualifier: module,
                        });
                    } else if kind == "import" {
                        scan_res.imports.push(crate::project::ast::ImportRef {
                            rel_path,
                            module: module.unwrap_or_default(),
                            item,
                            alias,
                        });
                    }
                }
            }
        }

        // Ф39.1: type-pass — резолв простых вызовов (Rust/Python) по импортам
        // и same-file; CALLS-рёбра получают provenance=RESOLVED
        // Ф41: резолв IMPORTS-рёбер во внутренние файлы (относительные Python,
        // Vite-алиасы `@/…`, импорты с `as`/через запятую) — иначе внешние
        // модули и «файлы-сироты» искажают fan-in/циклы.
        let resolved_imports = crate::project::ast::resolve_imports(&mut scan_res);
        if resolved_imports > 0 {
            info!("Резолв импортов: {resolved_imports} внутренних IMPORTS-рёбер");
        }

        let resolved_calls = crate::project::ast::resolve_calls(&mut scan_res);
        if resolved_calls > 0 {
            info!("Type-pass: резолвлено {resolved_calls} вызовов (CALLS, provenance=RESOLVED)");
        }

        // Ф49.4: INFERRED-мосты контракт↔код (HTTP-вызовы/gql/proto rpc)
        let bridges = crate::project::ast::resolve_bridges(&mut scan_res);
        if bridges > 0 {
            info!("Bridges: добавлено {bridges} INFERRED-мостов (SERVES_ENDPOINT/QUERIES_FIELD/PROVIDES_RPC)");
        }

        // Ф51.3: слияние внешних импортов с pkg:-узлами манифестов
        let merged = crate::project::ast::consolidate_external_imports(&mut scan_res);
        if merged > 0 {
            info!("Manifests: слито {merged} внешних импортов в pkg:-узлы");
        }

        // Если ничего не изменилось и нет удалённых файлов
        if incremental && scan_res.files_scanned == 0 && deleted_files.is_empty() {
            info!(
                "Инкрементальный скан: изменений не обнаружено для проекта '{}'",
                project_id
            );
            return Ok(scan_res);
        }

        let mut conn = self.conn.lock().unwrap();
        let tx = conn.transaction()?;

        // Ф80.2: фиксируем число семантических узлов до транзакции (shrink guard)
        let sem_before = count_semantic_nodes(&tx, project_id)?;

        // Если не инкрементальный скан — очищаем только не-семантические AST-данные проекта
        if !incremental {
            tx.execute(
                "DELETE FROM graph_nodes WHERE project_id = ?1 \
                 AND provenance IN ('SYNTAX', 'ast', 'EXTRACTED') \
                 AND NOT (meta IS NOT NULL AND (meta LIKE '%\"rationale\"%' OR meta LIKE '%\"author\"%' OR meta LIKE '%\"source_url\"%'))",
                params![project_id],
            )?;
            tx.execute(
                "DELETE FROM graph_edges WHERE project_id = ?1 AND provenance IN ('SYNTAX', 'ast', 'EXTRACTED')",
                params![project_id],
            )?;
            tx.execute(
                "DELETE FROM project_files WHERE project_id = ?1",
                params![project_id],
            )?;
        } else {
            // Удаляем только AST-узлы удалённых файлов (семантические узлы защищены!)
            for del_file in &deleted_files {
                tx.execute(
                    "DELETE FROM graph_nodes WHERE project_id = ?1 AND file_path = ?2 \
                     AND provenance IN ('SYNTAX', 'ast', 'EXTRACTED') \
                     AND NOT (meta IS NOT NULL AND (meta LIKE '%\"rationale\"%' OR meta LIKE '%\"author\"%' OR meta LIKE '%\"source_url\"%'))",
                    params![project_id, del_file],
                )?;
                tx.execute(
                    "DELETE FROM project_files WHERE project_id = ?1 AND rel_path = ?2",
                    params![project_id, del_file],
                )?;
            }

            // Для изменённых файлов удаляем только старые AST-узлы (не трогая manual/llm)
            for rel_path in scan_res.file_meta.keys() {
                tx.execute(
                    "DELETE FROM graph_nodes WHERE project_id = ?1 AND file_path = ?2 \
                     AND provenance IN ('SYNTAX', 'ast', 'EXTRACTED') \
                     AND NOT (meta IS NOT NULL AND (meta LIKE '%\"rationale\"%' OR meta LIKE '%\"author\"%' OR meta LIKE '%\"source_url\"%'))",
                    params![project_id, rel_path],
                )?;
            }
        }

        // Сохраняем узлы графа с Same-ID Semantic Protection (Ф80.2)
        let mut node_id_to_pk: std::collections::HashMap<String, i64> =
            std::collections::HashMap::new();
        // 71.2: тестовые узлы получают graph_nodes.kind_detail = 'test'
        let test_ids: std::collections::HashSet<&str> =
            scan_res.test_node_ids.iter().map(|s| s.as_str()).collect();

        for node in &scan_res.nodes {
            let kind_detail: Option<&str> = if test_ids.contains(node.node_id.as_str()) {
                Some("test")
            } else {
                None
            };
            // Ф80.2: если node_id занят семантическим узлом (manual/llm или meta с
            // rationale/author/source_url), AST-запись получает детерминированный суффикс `:ast`.
            let existing_sem: Option<(String, Option<String>)> = tx
                .query_row(
                    "SELECT provenance, meta FROM graph_nodes WHERE node_id = ?1 AND (deleted_at IS NULL OR deleted_at = '')",
                    params![node.node_id],
                    |r| Ok((r.get::<_, String>(0)?, r.get::<_, Option<String>>(1)?)),
                )
                .optional()?;
            let effective_node_id = match existing_sem {
                Some((ref prov, ref meta)) if is_semantic_node(prov, meta.as_deref()) => {
                    format!("{}:ast", node.node_id)
                }
                _ => node.node_id.clone(),
            };

            let pk: i64 = {
                let mut stmt = tx.prepare_cached(
                    r#"
                    INSERT INTO graph_nodes (
                        node_id, label, node_type, description, val, created_at, updated_at,
                        project_id, file_path, line_start, line_end, provenance, is_god_node,
                        kind_detail, subtokens
                    )
                    VALUES (?1, ?2, ?3, ?4, 1, ?5, ?5, ?6, ?7, ?8, ?9, 'SYNTAX', 0, ?10, ?11)
                    ON CONFLICT(node_id) DO UPDATE SET
                        label = excluded.label,
                        node_type = excluded.node_type,
                        description = excluded.description,
                        updated_at = excluded.updated_at,
                        project_id = excluded.project_id,
                        file_path = excluded.file_path,
                        line_start = excluded.line_start,
                        line_end = excluded.line_end,
                        provenance = 'SYNTAX',
                        kind_detail = excluded.kind_detail,
                        subtokens = excluded.subtokens
                    RETURNING id
                    "#
                )?;
                let subtokens = crate::db::schema::decompose_identifier(&node.label);
                stmt.query_row(
                    params![
                        effective_node_id,
                        node.label,
                        node.node_type,
                        node.description,
                        now,
                        project_id,
                        node.file_path,
                        node.line_start as i64,
                        node.line_end as i64,
                        kind_detail,
                        subtokens,
                    ],
                    |r| r.get(0),
                )?
            };
            node_id_to_pk.insert(node.node_id.clone(), pk);
            if effective_node_id != node.node_id {
                node_id_to_pk.insert(effective_node_id, pk);
            }
        }

        // Сохраняем ребра графа (Ф80.2: ранговая иерархия + collision-preserving `also_seen`)
        for edge in &scan_res.edges {
            let src_pk = if let Some(pk) = node_id_to_pk.get(&edge.source_node_id) {
                *pk
            } else {
                tx.query_row(
                    "SELECT id FROM graph_nodes WHERE node_id = ?1",
                    params![edge.source_node_id],
                    |r| r.get(0),
                )
                .optional()?
                .unwrap_or(0)
            };

            let dst_pk = if let Some(pk) = node_id_to_pk.get(&edge.target_node_id) {
                *pk
            } else {
                // Если узел-цель еще не существует (например, внешний модуль), создаем его;
                // Ф47.3 (ADR-AST-6): тип узла по префиксу node_id — единая таблица
                // реестра (ast::NODE_TYPE_BY_PREFIX), бывший if/else route:/table:
                let (auto_type, auto_label) =
                    crate::project::ast::node_type_for_prefix(&edge.target_node_id)
                        .unwrap_or(("ExternalModule", edge.target_node_id.clone()));
                tx.execute(
                    r#"
                    INSERT INTO graph_nodes (
                        node_id, label, node_type, description, val, created_at, updated_at,
                        project_id, provenance, subtokens
                    )
                    VALUES (?1, ?5, ?6, ?2, 1, ?3, ?3, ?4, 'SYNTAX', ?7)
                    ON CONFLICT(node_id) DO NOTHING
                    "#,
                    params![
                        edge.target_node_id,
                        format!("Внешний модуль/зависимость: {}", edge.target_node_id),
                        now,
                        project_id,
                        auto_label,
                        auto_type,
                        crate::db::schema::decompose_identifier(&auto_label),
                    ],
                )?;
                tx.query_row(
                    "SELECT id FROM graph_nodes WHERE node_id = ?1",
                    params![edge.target_node_id],
                    |r| r.get(0),
                )
                .optional()?
                .unwrap_or(0)
            };

            if src_pk > 0 && dst_pk > 0 {
                let conf = match edge.provenance.as_str() {
                    "HEURISTIC" | "INFERRED" => 0.5,
                    "RESOLVED" => 0.7,
                    _ => 1.0,
                };
                upsert_edge_preserving_also_seen(
                    &tx,
                    src_pk,
                    dst_pk,
                    &edge.label,
                    edge.weight,
                    &edge.context,
                    &now,
                    project_id,
                    &edge.provenance,
                    conf,
                )?;
            }
        }

        // Сохраняем/обновляем ast_refs для изменённых или всех файлов
        if !incremental {
            tx.execute("DELETE FROM ast_refs WHERE project_id = ?1", params![project_id])?;
        } else {
            for del_file in &deleted_files {
                tx.execute("DELETE FROM ast_refs WHERE project_id = ?1 AND rel_path = ?2", params![project_id, del_file])?;
            }
            for rel_path in scan_res.file_meta.keys() {
                tx.execute("DELETE FROM ast_refs WHERE project_id = ?1 AND rel_path = ?2", params![project_id, rel_path])?;
            }
        }

        {
            let mut insert_ref = tx.prepare_cached(
                "INSERT INTO ast_refs (project_id, rel_path, line, kind, name, module, item, alias, created_at)                  VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)"
            )?;
            for site in &scan_res.call_sites {
                if !incremental || scan_res.file_meta.contains_key(&site.rel_path) {
                    insert_ref.execute(params![
                        project_id,
                        site.rel_path,
                        site.line as i64,
                        "call",
                        site.name,
                        // 71.4: qualifier вызова (`helpers`, `self`) — в колонке
                        // module (для kind='call' она была всегда NULL), схема не меняется
                        site.qualifier,
                        None::<String>,
                        None::<String>,
                        now
                    ])?;
                }
            }
            for imp in &scan_res.imports {
                if !incremental || scan_res.file_meta.contains_key(&imp.rel_path) {
                    insert_ref.execute(params![
                        project_id,
                        imp.rel_path,
                        0i64,
                        "import",
                        imp.item.as_deref().unwrap_or(&imp.module),
                        Some(&imp.module),
                        imp.item.as_deref(),
                        imp.alias.as_deref(),
                        now
                    ])?;
                }
            }
        }

        // Сохраняем/обновляем хэши файлов в таблице project_files
        for (rel_path, hash) in &scan_res.file_hashes {
            let (file_size, lines_count) =
                scan_res.file_meta.get(rel_path).copied().unwrap_or((0, 0));
            tx.execute(
                r#"
                INSERT INTO project_files (project_id, rel_path, sha256, file_size, lines_count, updated_at)
                VALUES (?1, ?2, ?3, ?4, ?5, ?6)
                ON CONFLICT(project_id, rel_path) DO UPDATE SET
                    sha256 = excluded.sha256,
                    file_size = CASE WHEN excluded.file_size > 0 THEN excluded.file_size ELSE project_files.file_size END,
                    lines_count = CASE WHEN excluded.lines_count > 0 THEN excluded.lines_count ELSE project_files.lines_count END,
                    updated_at = excluded.updated_at
                "#,
                params![project_id, rel_path, hash, file_size as i64, lines_count as i64, now],
            )?;
        }

        // Фиксируем версию экстрактора вместе с результатами скана (атомарно).
        tx.execute(
            "INSERT OR REPLACE INTO kv (key, value) VALUES (?1, ?2)",
            params![
                format!("ast_extractor_version:{project_id}"),
                AST_EXTRACTOR_VERSION
            ],
        )?;

        // Обновляем время сканирования проекта
        tx.execute(
            "UPDATE projects SET last_scanned_at = ?1, updated_at = ?1 WHERE id = ?2",
            params![now, project_id],
        )?;

        // 71.8: co-change рёбра (GIT_HISTORY) — идемпотентная достройка при
        // каждом скане; только между существующими file:-узлами (висячих нет)
        let co_pairs = if crate::project::cochange::is_git_repo(Path::new(&project.root_path)) {
            crate::project::cochange::compute_pairs(Path::new(&project.root_path))
        } else {
            Vec::new()
        };
        let mut co_added = 0usize;
        for pair in &co_pairs {
            let a_pk: Option<i64> = tx
                .query_row(
                    "SELECT id FROM graph_nodes WHERE node_id = ?1",
                    params![format!("file:{}", pair.a)],
                    |r| r.get(0),
                )
                .optional()
                .unwrap_or(None);
            let b_pk: Option<i64> = tx
                .query_row(
                    "SELECT id FROM graph_nodes WHERE node_id = ?1",
                    params![format!("file:{}", pair.b)],
                    |r| r.get(0),
                )
                .optional()
                .unwrap_or(None);
            if let (Some(src_pk), Some(dst_pk)) = (a_pk, b_pk) {
                tx.execute(
                    r#"
                    INSERT INTO graph_edges (
                        source_id, target_id, label, weight, contexts, created_at,
                        project_id, provenance, confidence, updated_at
                    )
                    VALUES (?1, ?2, 'CO_CHANGES_WITH', ?3, ?4, ?5, ?6, 'GIT_HISTORY', ?3, ?5)
                    ON CONFLICT(source_id, target_id, label) DO UPDATE SET
                        weight = excluded.weight,
                        contexts = excluded.contexts,
                        updated_at = excluded.updated_at,
                        provenance = 'GIT_HISTORY',
                        confidence = excluded.confidence
                    "#,
                    params![
                        src_pk,
                        dst_pk,
                        pair.confidence(),
                        format!(
                            "вместе в {} коммитах (последние {}, ≤{} файлов)",
                            pair.count,
                            crate::project::cochange::MAX_COMMITS,
                            crate::project::cochange::MAX_COMMIT_FILES
                        ),
                        now,
                        project_id,
                    ],
                )?;
                co_added += 1;
            }
        }
        if co_added > 0 {
            info!("Co-change: добавлено/обновлено {co_added} рёбер CO_CHANGES_WITH (GIT_HISTORY)");
        }

        // Ф80.2: Semantic Shrink Guard — необъяснимая потеря семантических узлов
        // блокирует коммит без явного `force=true`.
        let sem_after = count_semantic_nodes(&tx, project_id)?;
        if !force && sem_after < sem_before {
            anyhow::bail!(
                "shrink guard: скан проекта '{}' уменьшил число семантических узлов ({} → {}); \
                 откат транзакции (передайте force=true для принудительной перезаписи)",
                project_id,
                sem_before,
                sem_after
            );
        }

        tx.commit()?;
        let emb_fp = conn
            .query_row(
                "SELECT value FROM kv WHERE key = 'embedding_fingerprint'",
                [],
                |r| r.get::<_, String>(0),
            )
            .unwrap_or_default();
        let _ = crate::project::blob_cache::save_blobs_for_scan(
            &conn,
            path_obj,
            project_id,
            AST_EXTRACTOR_VERSION,
            &emb_fp,
            &scan_res,
        );

        info!(
            "Сканирование проекта '{}' завершено: файлов {}, узлов {}, связей {}, строк {}",
            project_id,
            scan_res.files_scanned,
            scan_res.nodes.len(),
            scan_res.edges.len(),
            scan_res.lines_total
        );

        Ok(scan_res)
    }

    /// Импортировать граф из внешней SQLite базы CodeGraph (.codegraph/codegraph.db).
    pub fn import_codegraph(&self, project_id: &str, codegraph_db_path: &str) -> anyhow::Result<(usize, usize)> {
        let cg_conn = rusqlite::Connection::open_with_flags(
            codegraph_db_path,
            rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY | rusqlite::OpenFlags::SQLITE_OPEN_URI,
        )?;
        let now = chrono::Utc::now().to_rfc3339();

        let mut conn = self.conn.lock().unwrap();
        let tx = conn.transaction()?;

        let mut nodes_count = 0usize;
        let mut edges_count = 0usize;
        let mut cg_to_pk: std::collections::HashMap<String, i64> = std::collections::HashMap::new();

        // 1. Читаем nodes из CodeGraph
        {
            let mut stmt = cg_conn.prepare(
                "SELECT id, name, kind, file_path, start_line, end_line, signature, docstring FROM nodes"
            )?;
            let mut insert_node = tx.prepare_cached(
                "INSERT INTO graph_nodes (
                    node_id, label, node_type, description, val, created_at, updated_at,
                    project_id, file_path, line_start, line_end, provenance, is_god_node, subtokens
                 ) VALUES (?1, ?2, ?3, ?4, 1, ?5, ?5, ?6, ?7, ?8, ?9, 'codegraph', 0, ?10)
                 ON CONFLICT(node_id) DO UPDATE SET
                    label = excluded.label,
                    node_type = excluded.node_type,
                    description = excluded.description,
                    updated_at = excluded.updated_at,
                    provenance = 'codegraph',
                    subtokens = excluded.subtokens
                 RETURNING id"
            )?;

            let rows = stmt.query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, i64>(4)? as usize,
                    r.get::<_, i64>(5)? as usize,
                    r.get::<_, Option<String>>(6)?,
                    r.get::<_, Option<String>>(7)?,
                ))
            })?;

            for r in rows.flatten() {
                let (id, name, kind, file_path, start_line, end_line, sig, doc) = r;
                let desc = sig.or(doc).unwrap_or_else(|| format!("{kind} {name}"));
                let subtokens = crate::db::schema::decompose_identifier(&name);
                let pk: i64 = insert_node.query_row(
                    params![
                        format!("cg:{id}"),
                        name,
                        kind,
                        desc,
                        now,
                        project_id,
                        file_path,
                        start_line as i64,
                        end_line as i64,
                        subtokens,
                    ],
                    |row| row.get(0),
                )?;
                cg_to_pk.insert(id, pk);
                nodes_count += 1;
            }
        }

        // 2. Читаем edges из CodeGraph
        {
            let mut stmt = cg_conn.prepare("SELECT source, target, kind FROM edges")?;
            let mut insert_edge = tx.prepare_cached(
                "INSERT INTO graph_edges (
                    source_id, target_id, label, weight, contexts, created_at,
                    project_id, provenance, confidence, updated_at
                 ) VALUES (?1, ?2, ?3, 1.0, '', ?4, ?5, 'codegraph', 1.0, ?4)
                 ON CONFLICT(source_id, target_id, label) DO UPDATE SET
                    updated_at = excluded.updated_at,
                    provenance = 'codegraph'"
            )?;

            let rows = stmt.query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                ))
            })?;

            for r in rows.flatten() {
                let (src, dst, kind) = r;
                if let (Some(&src_pk), Some(&dst_pk)) = (cg_to_pk.get(&src), cg_to_pk.get(&dst)) {
                    insert_edge.execute(params![
                        src_pk,
                        dst_pk,
                        kind.to_uppercase(),
                        now,
                        project_id,
                    ])?;
                    edges_count += 1;
                }
            }
        }

        tx.commit()?;
        Ok((nodes_count, edges_count))
    }

    /// Статистика проекта.
    pub fn get_project_stats(&self, project_id: &str) -> anyhow::Result<ProjectStats> {
        let project = self
            .get_project(project_id)?
            .ok_or_else(|| anyhow::anyhow!("Проект '{}' не найден", project_id))?;

        let conn = self.conn.lock().unwrap();

        let total_nodes: i64 = conn.query_row(
            "SELECT COUNT(*) FROM graph_nodes WHERE project_id = ?1 AND (deleted_at IS NULL OR deleted_at = '')",
            params![project_id],
            |r| r.get(0),
        ).unwrap_or(0);

        let ast_nodes: i64 = conn.query_row(
            "SELECT COUNT(*) FROM graph_nodes WHERE project_id = ?1 AND provenance = 'SYNTAX' AND (deleted_at IS NULL OR deleted_at = '')",
            params![project_id],
            |r| r.get(0),
        ).unwrap_or(0);

        let total_edges: i64 = conn.query_row(
            "SELECT COUNT(*) FROM graph_edges WHERE project_id = ?1 AND (deleted_at IS NULL OR deleted_at = '')",
            params![project_id],
            |r| r.get(0),
        ).unwrap_or(0);

        let god_nodes: i64 = conn.query_row(
            "SELECT COUNT(*) FROM graph_nodes WHERE project_id = ?1 AND is_god_node = 1 AND (deleted_at IS NULL OR deleted_at = '')",
            params![project_id],
            |r| r.get(0),
        ).unwrap_or(0);

        Ok(ProjectStats {
            project_id: project.id,
            name: project.name,
            root_path: project.root_path,
            total_nodes: total_nodes as usize,
            ast_nodes: ast_nodes as usize,
            total_edges: total_edges as usize,
            god_nodes: god_nodes as usize,
            last_scanned_at: project.last_scanned_at,
        })
    }
}

/// Ищет корень проекта, поднимаясь вверх от начальной директории к ближайшим маркерам (.git, Cargo.toml, package.json и др.).
pub fn find_project_root(start_dir: &Path) -> PathBuf {
    let mut current = if start_dir.is_file() {
        start_dir.parent().unwrap_or(start_dir).to_path_buf()
    } else {
        start_dir.to_path_buf()
    };

    loop {
        if current.join(".git").exists()
            || current.join("Cargo.toml").exists()
            || current.join("package.json").exists()
            || current.join("pyproject.toml").exists()
            || current.join("requirements.txt").exists()
            || current.join("go.mod").exists()
            || current.join("composer.json").exists()
            || current.join("pubspec.yaml").exists()
            || current.join("pom.xml").exists()
            || current.join("build.gradle").exists()
        {
            return current;
        }

        if let Some(parent) = current.parent() {
            if parent == current {
                break;
            }
            current = parent.to_path_buf();
        } else {
            break;
        }
    }

    start_dir.to_path_buf()
}

/// Извлекает название, стек технологий и описание из манифестов репозитория.
pub fn detect_manifest_metadata(root: &Path) -> (String, Vec<String>, Option<String>) {
    let default_name = root
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| "project".to_string());
    let mut name = default_name.clone();
    let mut tech_stack = Vec::new();
    let mut description = None;

    // 1. Rust: Cargo.toml
    let cargo_toml = root.join("Cargo.toml");
    if cargo_toml.exists() {
        tech_stack.push("rust".to_string());
        if let Ok(content) = std::fs::read_to_string(&cargo_toml) {
            for line in content.lines() {
                let trimmed = line.trim();
                if trimmed.starts_with("name = ") {
                    let n = trimmed
                        .trim_start_matches("name = ")
                        .trim()
                        .trim_matches('"')
                        .trim_matches('\'');
                    if !n.is_empty() {
                        name = n.to_string();
                    }
                } else if trimmed.starts_with("description = ") && description.is_none() {
                    let d = trimmed
                        .trim_start_matches("description = ")
                        .trim()
                        .trim_matches('"')
                        .trim_matches('\'');
                    if !d.is_empty() {
                        description = Some(d.to_string());
                    }
                }
            }
        }
    }

    // 2. Node / TS: package.json
    let package_json = root.join("package.json");
    if package_json.exists() {
        if !tech_stack.contains(&"node".to_string()) {
            tech_stack.push("node".to_string());
        }
        if root.join("tsconfig.json").exists() && !tech_stack.contains(&"typescript".to_string()) {
            tech_stack.push("typescript".to_string());
        }
        if let Ok(content) = std::fs::read_to_string(&package_json) {
            if let Ok(v) = serde_json::from_str::<serde_json::Value>(&content) {
                if let Some(n) = v.get("name").and_then(|x| x.as_str()) {
                    if !n.is_empty() && name == default_name {
                        name = n.to_string();
                    }
                }
                if description.is_none() {
                    description = v
                        .get("description")
                        .and_then(|x| x.as_str())
                        .map(|s| s.to_string());
                }
                if v.get("dependencies").and_then(|d| d.get("react")).is_some()
                    && !tech_stack.contains(&"react".to_string())
                {
                    tech_stack.push("react".to_string());
                }
            }
        }
    }

    // 3. Python: pyproject.toml / requirements.txt
    if root.join("pyproject.toml").exists()
        || root.join("requirements.txt").exists()
        || root.join("setup.py").exists()
    {
        if !tech_stack.contains(&"python".to_string()) {
            tech_stack.push("python".to_string());
        }
        if let Ok(content) = std::fs::read_to_string(root.join("pyproject.toml")) {
            for line in content.lines() {
                let trimmed = line.trim();
                if trimmed.starts_with("name = ") {
                    let n = trimmed
                        .trim_start_matches("name = ")
                        .trim()
                        .trim_matches('"')
                        .trim_matches('\'');
                    if !n.is_empty() && name == default_name {
                        name = n.to_string();
                    }
                }
            }
        }
    }

    // 4. PHP: composer.json
    let composer_json = root.join("composer.json");
    if composer_json.exists() {
        if !tech_stack.contains(&"php".to_string()) {
            tech_stack.push("php".to_string());
        }
        if let Ok(content) = std::fs::read_to_string(&composer_json) {
            if let Ok(v) = serde_json::from_str::<serde_json::Value>(&content) {
                if let Some(n) = v.get("name").and_then(|x| x.as_str()) {
                    let short_name = n.split('/').next_back().unwrap_or(n);
                    if !short_name.is_empty() && name == default_name {
                        name = short_name.to_string();
                    }
                }
            }
        }
    }

    // 5. Go: go.mod
    let go_mod = root.join("go.mod");
    if go_mod.exists() {
        if !tech_stack.contains(&"go".to_string()) {
            tech_stack.push("go".to_string());
        }
        if let Ok(content) = std::fs::read_to_string(&go_mod) {
            for line in content.lines() {
                let trimmed = line.trim();
                if trimmed.starts_with("module ") {
                    let mod_path = trimmed.trim_start_matches("module ").trim();
                    let short_name = mod_path.split('/').next_back().unwrap_or(mod_path);
                    if !short_name.is_empty() && name == default_name {
                        name = short_name.to_string();
                    }
                    break;
                }
            }
        }
    }

    // 6. Dart/Flutter: pubspec.yaml
    if root.join("pubspec.yaml").exists() && !tech_stack.contains(&"dart".to_string()) {
        tech_stack.push("dart".to_string());
    }

    // 7. Java: pom.xml / build.gradle
    if (root.join("pom.xml").exists() || root.join("build.gradle").exists())
        && !tech_stack.contains(&"java".to_string())
    {
        tech_stack.push("java".to_string());
    }

    // 8. C#: *.csproj / *.sln в корне
    if let Ok(entries) = std::fs::read_dir(root) {
        for entry in entries.flatten() {
            let is_cs = entry
                .path()
                .extension()
                .and_then(|s| s.to_str())
                .map(|s| s == "csproj" || s == "sln")
                .unwrap_or(false);
            if is_cs {
                if !tech_stack.contains(&"csharp".to_string()) {
                    tech_stack.push("csharp".to_string());
                }
                break;
            }
        }
    }

    // 9. Kotlin: build.gradle.kts
    if root.join("build.gradle.kts").exists() && !tech_stack.contains(&"kotlin".to_string()) {
        tech_stack.push("kotlin".to_string());
    }

    // 10. Swift: Package.swift
    if root.join("Package.swift").exists() && !tech_stack.contains(&"swift".to_string()) {
        tech_stack.push("swift".to_string());
    }

    // 11. Ruby: Gemfile
    if root.join("Gemfile").exists() && !tech_stack.contains(&"ruby".to_string()) {
        tech_stack.push("ruby".to_string());
    }

    // 12. C/C++: CMakeLists.txt / Makefile
    if (root.join("CMakeLists.txt").exists() || root.join("Makefile").exists())
        && !tech_stack.contains(&"cpp".to_string())
    {
        tech_stack.push("cpp".to_string());
    }

    // 13. Vue / Svelte: зависимости package.json
    if let Ok(content) = std::fs::read_to_string(root.join("package.json")) {
        if let Ok(v) = serde_json::from_str::<serde_json::Value>(&content) {
            let sections = [v.get("dependencies"), v.get("devDependencies")];
            let has_dep = |key: &str| {
                sections
                    .iter()
                    .any(|s| s.and_then(|d| d.get(key)).is_some())
            };
            if has_dep("vue") && !tech_stack.contains(&"vue".to_string()) {
                tech_stack.push("vue".to_string());
            }
            if has_dep("svelte") && !tech_stack.contains(&"svelte".to_string()) {
                tech_stack.push("svelte".to_string());
            }
        }
    }

    // 14. Scala: build.sbt
    if root.join("build.sbt").exists() && !tech_stack.contains(&"scala".to_string()) {
        tech_stack.push("scala".to_string());
    }

    // 15. Elixir: mix.exs
    if root.join("mix.exs").exists() && !tech_stack.contains(&"elixir".to_string()) {
        tech_stack.push("elixir".to_string());
    }

    // Если нет описания - проверяем первую текстовую строку в README.md
    if description.is_none() {
        if let Ok(content) = std::fs::read_to_string(root.join("README.md")) {
            for line in content.lines() {
                let trimmed = line.trim();
                if !trimmed.is_empty() && !trimmed.starts_with('#') {
                    description = Some(trimmed.chars().take(200).collect());
                    break;
                }
            }
        }
    }

    // Ф51.4: маркеры форматов v1.7 по файлам репозитория (шумоустойчиво:
    // Solidity/Zig/Jupyter — только при ≥2 файлах формата)
    {
        use std::collections::HashMap;
        let mut counts: HashMap<&str, usize> = HashMap::new();
        let mut walker = ignore::WalkBuilder::new(root);
        walker.hidden(true).git_ignore(true);
        for entry in walker.build().flatten().take(20_000) {
            if !entry.file_type().is_some_and(|ft| ft.is_file()) {
                continue;
            }
            let p = entry.path();
            let name = p
                .file_name()
                .map(|n| n.to_string_lossy().to_lowercase())
                .unwrap_or_default();
            let ext = p
                .extension()
                .and_then(|e| e.to_str())
                .map(|e| e.to_lowercase())
                .unwrap_or_default();
            let path_l = p.to_string_lossy().to_lowercase();
            if name == "openapi.yaml" || name == "openapi.json" || name == "swagger.json" {
                *counts.entry("openapi").or_default() += 1;
            }
            if ext == "proto" {
                *counts.entry("protobuf").or_default() += 1;
            }
            if ext == "graphql" || ext == "gql" {
                *counts.entry("graphql").or_default() += 1;
            }
            if name == "dockerfile"
                || name.ends_with(".dockerfile")
                || name.starts_with("dockerfile.")
                || name == "compose.yaml"
                || name == "compose.yml"
                || name == "docker-compose.yml"
            {
                *counts.entry("docker").or_default() += 1;
            }
            if ext == "tf" || ext == "tfvars" || ext == "hcl" {
                *counts.entry("terraform").or_default() += 1;
            }
            if path_l.contains("k8s/") || path_l.contains("kubernetes/") || name == "chart.yaml" {
                *counts.entry("kubernetes").or_default() += 1;
            }
            if ext == "ipynb" {
                *counts.entry("jupyter").or_default() += 1;
            }
            if ext == "sol" {
                *counts.entry("solidity").or_default() += 1;
            }
            if name == "build.zig" {
                *counts.entry("zig").or_default() += 1;
            }
        }
        for (marker, min_count) in [
            ("openapi", 1),
            ("protobuf", 1),
            ("graphql", 1),
            ("docker", 1),
            ("terraform", 1),
            ("kubernetes", 1),
            ("jupyter", 2),
            ("solidity", 2),
            ("zig", 2),
        ] {
            if counts.get(marker).copied().unwrap_or(0) >= min_count
                && !tech_stack.contains(&marker.to_string())
            {
                tech_stack.push(marker.to_string());
            }
        }
    }

    (name, tech_stack, description)
}

/// Ф80.2: ранг достоверности происхождения ребра (`SYNTAX > RESOLVED > HEURISTIC > GIT_HISTORY`).
pub fn provenance_rank(p: &str) -> u8 {
    match p {
        "SYNTAX" | "EXTRACTED" | "ast" => 4,
        "RESOLVED" | "manual" | "llm" => 3,
        "HEURISTIC" | "INFERRED" => 2,
        "GIT_HISTORY" => 1,
        _ => 0,
    }
}

/// Ф80.2: является ли узел семантическим (защищённым от перезаписи AST-сканом).
pub fn is_semantic_node(provenance: &str, meta: Option<&str>) -> bool {
    if !matches!(provenance, "SYNTAX" | "ast" | "EXTRACTED") {
        return true;
    }
    let Some(m) = meta else { return false };
    m.contains("\"rationale\"") || m.contains("\"author\"") || m.contains("\"source_url\"")
}

/// Ф80.2: подсчитать активные семантические узлы проекта (для shrink guard).
fn count_semantic_nodes(conn: &Connection, project_id: &str) -> rusqlite::Result<i64> {
    conn.query_row(
        "SELECT COUNT(*) FROM graph_nodes \
         WHERE project_id = ?1 AND (deleted_at IS NULL OR deleted_at = '') \
           AND (provenance NOT IN ('SYNTAX', 'ast', 'EXTRACTED') \
                OR (meta IS NOT NULL AND (meta LIKE '%\"rationale\"%' OR meta LIKE '%\"author\"%' OR meta LIKE '%\"source_url\"%')))",
        params![project_id],
        |r| r.get(0),
    )
}

/// Ф80.2: добавить запись о проигравшем происхождении ребра в JSON `meta.also_seen`
/// (дедупликация по `(provenance, context)`, кап 10 записей).
pub fn merge_edge_also_seen(
    old_meta: Option<&str>,
    provenance: &str,
    confidence: f64,
    context: &str,
) -> String {
    let mut obj = old_meta
        .and_then(|s| serde_json::from_str::<serde_json::Value>(s).ok())
        .and_then(|v| v.as_object().cloned())
        .unwrap_or_default();
    let mut seen: Vec<serde_json::Value> = obj
        .get("also_seen")
        .and_then(|v| v.as_array().cloned())
        .unwrap_or_default();
    let dup = seen.iter().any(|item| {
        item.get("provenance").and_then(|v| v.as_str()) == Some(provenance)
            && item.get("context").and_then(|v| v.as_str()) == Some(context)
    });
    if !dup {
        seen.push(serde_json::json!({
            "provenance": provenance,
            "confidence": confidence,
            "context": context,
        }));
        if seen.len() > 10 {
            let drain = seen.len() - 10;
            seen.drain(0..drain);
        }
    }
    obj.insert("also_seen".to_string(), serde_json::Value::Array(seen));
    serde_json::Value::Object(obj).to_string()
}

/// Ф80.2: upsert ребра с ранговой иерархией и сохранением проигравшего в `meta.also_seen`.
#[allow(clippy::too_many_arguments)]
pub fn upsert_edge_preserving_also_seen(
    conn: &Connection,
    src_pk: i64,
    dst_pk: i64,
    label: &str,
    weight: f64,
    context: &str,
    now: &str,
    project_id: &str,
    new_prov: &str,
    new_conf: f64,
) -> rusqlite::Result<()> {
    let existing: Option<(String, f64, Option<String>, Option<String>)> = conn
        .query_row(
            "SELECT provenance, confidence, contexts, meta FROM graph_edges \
             WHERE source_id = ?1 AND target_id = ?2 AND label = ?3",
            params![src_pk, dst_pk, label],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .optional()?;

    match existing {
        None => {
            conn.execute(
                r#"
                INSERT INTO graph_edges (
                    source_id, target_id, label, weight, contexts, created_at,
                    project_id, provenance, confidence, updated_at, meta
                )
                VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?6, NULL)
                "#,
                params![
                    src_pk, dst_pk, label, weight, context, now, project_id, new_prov, new_conf
                ],
            )?;
        }
        Some((old_prov, old_conf, old_ctx, old_meta)) => {
            let old_ctx_str = old_ctx.as_deref().unwrap_or("");
            let new_rank = provenance_rank(new_prov);
            let old_rank = provenance_rank(&old_prov);
            if new_rank > old_rank {
                let meta_json = merge_edge_also_seen(
                    old_meta.as_deref(),
                    &old_prov,
                    old_conf,
                    old_ctx_str,
                );
                conn.execute(
                    r#"
                    UPDATE graph_edges SET
                        weight = ?4, contexts = ?5, updated_at = ?6, project_id = ?7,
                        provenance = ?8, confidence = ?9, meta = ?10, deleted_at = NULL
                    WHERE source_id = ?1 AND target_id = ?2 AND label = ?3
                    "#,
                    params![
                        src_pk, dst_pk, label, weight, context, now, project_id, new_prov,
                        new_conf, meta_json
                    ],
                )?;
            } else if new_rank < old_rank {
                let meta_json =
                    merge_edge_also_seen(old_meta.as_deref(), new_prov, new_conf, context);
                conn.execute(
                    "UPDATE graph_edges SET meta = ?4, updated_at = ?5 \
                     WHERE source_id = ?1 AND target_id = ?2 AND label = ?3",
                    params![src_pk, dst_pk, label, meta_json, now],
                )?;
            } else {
                let meta_json = if old_prov != new_prov || old_ctx_str != context {
                    Some(merge_edge_also_seen(
                        old_meta.as_deref(),
                        &old_prov,
                        old_conf,
                        old_ctx_str,
                    ))
                } else {
                    old_meta
                };
                conn.execute(
                    r#"
                    UPDATE graph_edges SET
                        weight = ?4, contexts = ?5, updated_at = ?6, project_id = ?7,
                        provenance = ?8, confidence = ?9, meta = ?10, deleted_at = NULL
                    WHERE source_id = ?1 AND target_id = ?2 AND label = ?3
                    "#,
                    params![
                        src_pk, dst_pk, label, weight, context, now, project_id, new_prov,
                        new_conf, meta_json
                    ],
                )?;
            }
        }
    }
    Ok(())
}
