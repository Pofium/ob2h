//! Интеграционный тест миграции M14 (Фаза 80.1):
//! добавление nullable-колонок `graph_edges.meta` (also_seen) и `graph_nodes.meta`
//! (семантические метаданные для shrink guard).

use rusqlite::Connection;
use ob2h::db::schema::{migrate, schema_version, SCHEMA_VERSION};

fn has_column(conn: &Connection, table: &str, name: &str) -> anyhow::Result<bool> {
    let mut stmt = conn.prepare(&format!("PRAGMA table_info({table})"))?;
    let mut rows = stmt.query_map([], |r| r.get::<_, String>(1))?;
    Ok(rows.any(|c| c.as_deref() == Ok(name)))
}

#[test]
fn test_fresh_db_m14_migration() -> anyhow::Result<()> {
    let conn = Connection::open_in_memory()?;
    migrate(&conn)?;
    assert_eq!(schema_version(&conn), SCHEMA_VERSION);
    const { assert!(SCHEMA_VERSION >= 14) };
    assert!(has_column(&conn, "graph_edges", "meta")?);
    assert!(has_column(&conn, "graph_nodes", "meta")?);
    // Повторный вызов migrate идемпотентен
    migrate(&conn)?;
    assert_eq!(schema_version(&conn), SCHEMA_VERSION);
    Ok(())
}

#[test]
fn test_v13_to_v14_upgrade_preserves_existing_rows() -> anyhow::Result<()> {
    let conn = Connection::open_in_memory()?;
    for v in [
        ob2h::db::schema::MIGRATION_V1,
        ob2h::db::schema::MIGRATION_V2,
        ob2h::db::schema::MIGRATION_V3,
        ob2h::db::schema::MIGRATION_V4,
        ob2h::db::schema::MIGRATION_V5,
        ob2h::db::schema::MIGRATION_V6,
        ob2h::db::schema::MIGRATION_V7,
        ob2h::db::schema::MIGRATION_V8,
        ob2h::db::schema::MIGRATION_V9,
        ob2h::db::schema::MIGRATION_V10,
        ob2h::db::schema::MIGRATION_V11,
        ob2h::db::schema::MIGRATION_V12,
        ob2h::db::schema::MIGRATION_V12_FTS_REBUILD,
        ob2h::db::schema::MIGRATION_V13,
    ] {
        conn.execute_batch(v)?;
    }
    conn.execute(
        "INSERT OR REPLACE INTO kv (key, value) VALUES ('schema_version', '13')",
        [],
    )?;
    conn.execute(
        "INSERT INTO graph_nodes (id, node_id, label, node_type, provenance, created_at, updated_at) \
         VALUES (1, 'fn:a.rs:f', 'f', 'Function', 'manual', '2026-01-01', '2026-01-01')",
        [],
    )?;
    conn.execute(
        "INSERT INTO graph_edges (source_id, target_id, label, provenance, created_at) \
         VALUES (1, 1, 'CALLS', 'HEURISTIC', '2026-01-01')",
        [],
    )?;

    migrate(&conn)?;
    assert_eq!(schema_version(&conn), SCHEMA_VERSION);
    assert!(has_column(&conn, "graph_edges", "meta")?);
    assert!(has_column(&conn, "graph_nodes", "meta")?);

    let meta_edge: Option<String> = conn.query_row(
        "SELECT meta FROM graph_edges WHERE source_id = 1 AND target_id = 1",
        [],
        |r| r.get(0),
    )?;
    assert!(meta_edge.is_none());
    let meta_node: Option<String> = conn.query_row(
        "SELECT meta FROM graph_nodes WHERE id = 1",
        [],
        |r| r.get(0),
    )?;
    assert!(meta_node.is_none());
    Ok(())
}
