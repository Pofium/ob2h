//! OB2H (OmnesBot to Harness) на Rust.
//! Локальное персональное MCP-хранилище знаний для агента Hermes.

pub mod backup;
pub mod cli;
pub mod config;
pub mod consolidator;
pub mod db;
pub mod dream;
pub mod embedding;
pub mod extractor;
pub mod graph;
pub mod ingest;
pub mod lifecycle;
pub mod llm;
pub mod mcp;
pub mod memory;
pub mod project;
pub mod secrets;
pub mod ralph;
pub mod sync;
pub mod update;
pub mod vector;
pub mod viewer;
pub mod workspace;

use std::sync::Arc;
use tokio::sync::Mutex;

use backup::BackupManager;
use config::Settings;
use consolidator::{Consolidator, PendingSession};
use db::Database;
use dream::{AutoDreamWorker, Dream};
use embedding::provider_for;
use graph::GraphService;
use llm::make_llm;
use mcp::AppContext;
use project::ProjectService;
use ralph::RalphService;
use sync::SyncManager;
use memory::MemoryService;
use workspace::{GitStore, Workspace};

/// Инициализация контекста приложения
pub fn init_app(settings: Settings) -> anyhow::Result<Arc<AppContext>> {
    settings.ensure_dirs()?;

    let db = Database::new(settings.db_path())?;
    // Ф35.1: регистрация расширения sqlite-vec до открытия соединений
    // (auto_extension действует на соединения, открытые после вызова).
    crate::vector::vec0::register_once();
    let embedder = provider_for(&settings);
    let memory = Arc::new(
        MemoryService::new(db.clone(), embedder.clone()).with_rrf_k(settings.ppr_config.rrf_k),
    );
    let workspace = Arc::new(Workspace::new(settings.workspace_dir()));
    // Ф35.4: ретеншн daily-логов — старые упаковываются в archive/YYYY-MM.jsonl.gz
    // (архивация, не удаление); ошибки не валят старт.
    match workspace.archive_old_logs(settings.log_retention_days) {
        Ok(files) if !files.is_empty() => {
            eprintln!(
                "ob2h: workspace-архив: упаковано {} daily-логов ({:?})",
                files.len(),
                files
            );
        }
        Ok(_) => {}
        Err(e) => eprintln!("ob2h: workspace-архив не удался: {e}"),
    }
    let gitstore = Arc::new(GitStore::new(settings.workspace_dir()));
    let llm = make_llm(&settings);
    let consolidator = Arc::new(Consolidator::new(workspace.clone(), llm.clone(), settings.clone()));
    let pending_session = Arc::new(Mutex::new(PendingSession::new()));
    let graph = Arc::new(
        GraphService::new(db.clone(), embedder.clone())
            .with_ppr_config(settings.ppr_config.clone()),
    );
    let project = Arc::new(ProjectService::new_with_embedder(db.conn_arc(), Some(embedder.clone())));
    let ralph = Arc::new(RalphService::new(db.clone(), project.clone(), settings.data_dir.clone()));
    let secrets = Arc::new(crate::secrets::SecretsService::new(db.conn_arc(), settings.secrets_ttl_min * 60));
    let dream = Arc::new(Dream::new(
        workspace.clone(),
        gitstore.clone(),
        llm.clone(),
        settings.clone(),
        db.clone(),
        Some(graph.clone()),
        Some(memory.clone()),
        Some(ralph.clone()),
    ));
    let backup = Arc::new(BackupManager::new(settings.clone(), db.clone()));
    let sync = Arc::new(SyncManager::new(
        settings.clone(),
        db.clone(),
        embedder.clone(),
        backup.clone(),
    ));
    let dream_lock = Arc::new(Mutex::new(()));
    let active_workspace = Arc::new(tokio::sync::RwLock::new(None));
    let active_project_id = Arc::new(tokio::sync::RwLock::new(None));
    let watcher = Arc::new(crate::project::ProjectWatcher::new(
        project.clone(),
        settings.watcher_debounce_ms,
    ));
    // v1.9.9 Ф64: уроки (lessons) — процедурный опыт с confidence/decay
    let lessons = Arc::new(crate::lifecycle::LessonsService::new(db.clone()));
    // v1.9.9 Ф65: слоты рабочего контекста (pinned-единицы с sizeLimit)
    let slots = Arc::new(crate::lifecycle::SlotsService::new(db.clone()));
    let scan_jobs = Arc::new(crate::project::ScanJobManager::new(
        project.clone(),
        db.conn_arc(),
    ));
    let telemetry = Arc::new(crate::graph::telemetry::AccessTelemetryBuffer::default());

    Ok(Arc::new(AppContext {
        settings,
        db,
        embedder,
        memory,
        workspace,
        gitstore,
        llm,
        consolidator,
        pending_session,
        graph,
        project,
        dream,
        backup,
        sync,
        ralph,
        secrets,
        lessons,
        slots,
        dream_lock,
        active_workspace,
        active_project_id,
        watcher,
        scan_jobs,
        telemetry,
    }))
}

/// Запуск фоновых воркеров (AutoDream, AutoSync)
pub fn start_background_workers(ctx: Arc<AppContext>) {
    if ctx.settings.autodream_enabled {
        let worker = Arc::new(AutoDreamWorker::new(
            ctx.dream.clone(),
            ctx.workspace.clone(),
            ctx.memory.clone(),
            ctx.lessons.clone(),
            ctx.settings.clone(),
            Some(ctx.sync.clone()),
            ctx.gitstore.clone(),
            ctx.db.clone(),
        ));
        worker.start();
    }

    if ctx.settings.autosync_enabled {
        let sync_worker = Arc::new(crate::sync::AutoSyncWorker::new(
            ctx.sync.clone(),
            ctx.settings.autosync_interval_minutes,
            ctx.settings.autosync_enabled,
        ));
        sync_worker.start();
    }
}
