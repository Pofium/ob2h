//! Интеграционный тест сканирования проектов, выявления God Nodes и генерации отчетов (Фаза 12).

use std::fs;
use tempfile::tempdir;
use ob2h::db::Database;
use ob2h::graph::GraphAnalytics;
use ob2h::project::ProjectService;

#[test]
fn test_project_scan_and_analytics() -> anyhow::Result<()> {
    let db = Database::in_memory()?;
    let project_service = ProjectService::new(db.conn_arc());

    // Создаем временную директорию с кодом
    let tmp_dir = tempdir()?;
    let src_dir = tmp_dir.path().join("src");
    fs::create_dir_all(&src_dir)?;

    let main_rs = r#"
    use crate::auth::AuthService;
    use crate::db::DbPool;

    pub struct Server {
        auth: AuthService,
        db: DbPool,
    }

    pub fn main() {
        println!("start");
    }
    "#;

    let auth_rs = r#"
    pub struct AuthService;
    impl AuthService {
        pub fn login(&self) {}
    }
    "#;

    fs::write(src_dir.join("main.rs"), main_rs)?;
    fs::write(src_dir.join("auth.rs"), auth_rs)?;

    // 1. Регистрируем проект
    let p = project_service.register_project(
        "test_proj",
        "Test Project",
        tmp_dir.path().to_str().unwrap(),
        Some("A sample project for testing"),
        Some(&["rust".to_string()]),
    )?;
    assert_eq!(p.id, "test_proj");

    // 2. Сканируем проект
    let scan_res = project_service.scan_project("test_proj", None, false)?;
    assert!(scan_res.files_scanned >= 2);
    assert!(!scan_res.nodes.is_empty());
    assert!(!scan_res.edges.is_empty());

    // 3. Вычисляем God Nodes и генерируем отчет
    let report = db.with_conn(|conn| {
        GraphAnalytics::generate_project_report(conn, "test_proj")
    })?;

    assert_eq!(report.project_id, "test_proj");
    assert!(report.total_nodes > 0);
    assert!(!report.markdown_summary.is_empty());
    assert!(report.markdown_summary.contains("Test Project"));

    // 4. Проверяем генерацию <project_context>
    let ctx = db.with_conn(|conn| {
        GraphAnalytics::build_project_context(conn, "test_proj", Some("auth"))
    })?;

    assert!(ctx.contains("<project_context id=\"test_proj\">"));
    assert!(ctx.contains("</project_context>"));

    Ok(())
}

#[test]
fn test_detect_project_by_path_boundaries() -> anyhow::Result<()> {
    let db = Database::in_memory()?;
    let project_service = ProjectService::new(db.conn_arc());

    let tmp_root = tempdir()?;
    let app_dir = tmp_root.path().join("app");
    let app_test_dir = tmp_root.path().join("app-test");
    let nested_dir = app_dir.join("nested");
    fs::create_dir_all(&app_dir)?;
    fs::create_dir_all(&app_test_dir)?;
    fs::create_dir_all(&nested_dir)?;

    project_service.register_project("app", "App", app_dir.to_str().unwrap(), None, None)?;
    project_service.register_project("nested", "Nested", nested_dir.to_str().unwrap(), None, None)?;

    // 1. Точное совпадение
    let detected = project_service.detect_project_by_path(app_dir.to_str().unwrap())?;
    assert_eq!(detected.unwrap().id, "app");

    // 2. Вложенная директория внутри app
    let sub = app_dir.join("src");
    fs::create_dir_all(&sub)?;
    let detected_sub = project_service.detect_project_by_path(sub.to_str().unwrap())?;
    assert_eq!(detected_sub.unwrap().id, "app");

    // 3. Директория с похожим префиксом "app-test" НЕ должна матчиться на "app"
    let detected_diff = project_service.detect_project_by_path(app_test_dir.to_str().unwrap())?;
    assert!(detected_diff.is_none());

    // 4. Более глубокий (nested) проект должен иметь приоритет над родительским
    let detected_nested = project_service.detect_project_by_path(nested_dir.to_str().unwrap())?;
    assert_eq!(detected_nested.unwrap().id, "nested");

    Ok(())
}

/// Ф80.2: collision-preserving `also_seen` при ранговом слиянии рёбер.
#[test]
fn test_edge_collision_preserves_also_seen() -> anyhow::Result<()> {
    use ob2h::project::upsert_edge_preserving_also_seen;
    use rusqlite::params;

    let db = Database::in_memory()?;
    db.with_conn(|conn| {
        conn.execute(
            "INSERT INTO projects (id, name, root_path, created_at, updated_at) VALUES ('p1', 'P1', '/tmp/p1', '2026-01-01', '2026-01-01')",
            [],
        )?;
        conn.execute(
            "INSERT INTO graph_nodes (id, node_id, label, node_type, project_id, provenance, created_at, updated_at) \
             VALUES (1, 'fn:a.rs:a', 'a', 'Function', 'p1', 'SYNTAX', '2026-01-01', '2026-01-01'), \
                    (2, 'fn:b.rs:b', 'b', 'Function', 'p1', 'SYNTAX', '2026-01-01', '2026-01-01')",
            [],
        )?;
        // 1. Сначала приходит эвристическое ребро (rank 2)
        upsert_edge_preserving_also_seen(conn, 1, 2, "CALLS", 1.0, "typepass:virtual:b", "2026-01-01", "p1", "HEURISTIC", 0.5)?;
        // 2. Затем приходит RESOLVED (rank 3) — побеждает, HEURISTIC уходит в also_seen
        upsert_edge_preserving_also_seen(conn, 1, 2, "CALLS", 1.0, "typepass:import:b.rs", "2026-01-02", "p1", "RESOLVED", 0.7)?;
        // 3. Затем приходит GIT_HISTORY (rank 1) — НЕ понижает RESOLVED, добавляется в also_seen
        upsert_edge_preserving_also_seen(conn, 1, 2, "CALLS", 0.6, "cochange:5", "2026-01-03", "p1", "GIT_HISTORY", 0.6)?;

        let (prov, conf, meta): (String, f64, Option<String>) = conn.query_row(
            "SELECT provenance, confidence, meta FROM graph_edges WHERE source_id = 1 AND target_id = 2 AND label = 'CALLS'",
            params![],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )?;
        assert_eq!(prov, "RESOLVED");
        assert!((conf - 0.7).abs() < 1e-9);
        let meta_v: serde_json::Value = serde_json::from_str(meta.as_deref().unwrap_or("{}")).unwrap();
        let arr = meta_v["also_seen"].as_array().expect("also_seen array");
        assert_eq!(arr.len(), 2, "должны сохраниться оба проигравших источника: {arr:?}");
        assert!(arr.iter().any(|x| x["provenance"] == "HEURISTIC"));
        assert!(arr.iter().any(|x| x["provenance"] == "GIT_HISTORY"));
        Ok(())
    })?;
    Ok(())
}

/// Ф80.2: Same-ID Semantic Protection (`:ast` суффикс) + защита семантических узлов
/// от удаления при инкрементальном и полном AST-рескане.
#[test]
fn test_semantic_same_id_protection_and_incremental_preserve() -> anyhow::Result<()> {
    use rusqlite::params;

    let tmp = tempdir()?;
    let src = tmp.path().join("src");
    fs::create_dir_all(&src)?;
    fs::write(src.join("auth.rs"), "pub fn verify() { }\n")?;

    let db = Database::in_memory()?;
    let svc = ProjectService::new(db.conn_arc());
    svc.register_project("sem_p", "Sem", tmp.path().to_str().unwrap(), None, Some(&["rust".into()]))?;

    // Семантический узел (manual) с тем же node_id, что породит AST для verify(),
    // плюс ещё один ручной узел с привязкой к тому же file_path.
    db.with_conn(|conn| {
        conn.execute(
            "INSERT INTO graph_nodes (node_id, label, node_type, description, file_path, project_id, provenance, meta, created_at, updated_at) \
             VALUES ('fn:src/auth.rs:verify', 'verify', 'Function', 'Критическая проверка подписи', 'src/auth.rs', 'sem_p', 'manual', '{\"author\":\"alice\",\"rationale\":\"PCI-DSS\"}', '2026-01-01', '2026-01-01')",
            [],
        )?;
        conn.execute(
            "INSERT INTO graph_nodes (node_id, label, node_type, description, file_path, project_id, provenance, meta, created_at, updated_at) \
             VALUES ('sem:auth_note', 'AuthPolicy', 'Concept', 'Ручная заметка', 'src/auth.rs', 'sem_p', 'llm', '{\"source_url\":\"https://internal/adr-1\"}', '2026-01-01', '2026-01-01')",
            [],
        )?;
        Ok(())
    })?;

    // Полный скан — семантический узел НЕ перезатирается, AST получает `:ast`
    svc.scan_project("sem_p", None, false)?;

    // Меняем файл и делаем инкрементальный рескан — ручные узлы файла НЕ удаляются
    fs::write(src.join("auth.rs"), "pub fn verify() { let _ = 1; }\n")?;
    svc.scan_project("sem_p", None, true)?;

    db.with_conn(|conn| {
        let (prov, desc): (String, String) = conn.query_row(
            "SELECT provenance, description FROM graph_nodes WHERE node_id = 'fn:src/auth.rs:verify'",
            params![],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?;
        assert_eq!(prov, "manual", "семантический узел не должен перезаписываться AST");
        assert_eq!(desc, "Критическая проверка подписи");

        let ast_copy: i64 = conn.query_row(
            "SELECT COUNT(*) FROM graph_nodes WHERE node_id = 'fn:src/auth.rs:verify:ast' AND provenance = 'SYNTAX'",
            [],
            |r| r.get(0),
        )?;
        assert_eq!(ast_copy, 1, "AST-двойник должен получить детерминированный суффикс :ast");

        let note_alive: i64 = conn.query_row(
            "SELECT COUNT(*) FROM graph_nodes WHERE node_id = 'sem:auth_note' AND provenance = 'llm'",
            [],
            |r| r.get(0),
        )?;
        assert_eq!(note_alive, 1, "инкрементальный рескан не должен стирать llm-узлы файла");
        Ok(())
    })?;
    Ok(())
}
