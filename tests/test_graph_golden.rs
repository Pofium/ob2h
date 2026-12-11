//! Ф69.3 + Ф82.1 (omnes-improvements): graph_golden — 24 multi-hop кейса на
//! детерминированном графе-фикстуре (`seed_graph_golden_fixture`).
//! Ожидания — node_id из `tests/fixtures/graph_golden.jsonl`; выдача — `ppr_search_with_config`.

use std::collections::HashSet;
use std::sync::Arc;

use ob2h::cli::bench::{
    eval_graph_golden, load_golden, seed_graph_golden_fixture, GRAPH_GOLDEN_PROJ,
    GRAPH_GOLDEN_SUPERSEDED_ID,
};
use ob2h::db::Database;
use ob2h::embedding::FakeEmbedding;
use ob2h::graph::pagerank::PprWeightsConfig;
use ob2h::graph::GraphService;

fn golden_path() -> std::path::PathBuf {
    std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/graph_golden.jsonl")
}

#[tokio::test]
async fn graph_golden_multi_hop_reachable() {
    let cases = load_golden(&golden_path()).expect("graph_golden загружается");
    assert_eq!(cases.len(), 24, "ожидается ровно 24 multi-hop кейса");

    let db = Database::in_memory().expect("db in memory");
    seed_graph_golden_fixture(&db).expect("seed fixture");
    let cfg = PprWeightsConfig::default();
    let graph = GraphService::new(db, Arc::new(FakeEmbedding::new(384))).with_ppr_config(cfg.clone());

    let id_map: std::collections::HashMap<i64, String> = graph
        .all_node_ids(GRAPH_GOLDEN_PROJ)
        .expect("all_node_ids")
        .into_iter()
        .collect();

    let _ = graph
        .ppr_search_with_config("прогрев", Some(GRAPH_GOLDEN_PROJ), 5, &cfg)
        .await;

    for case in &cases {
        let hits = graph
            .ppr_search_with_config(&case.query, Some(GRAPH_GOLDEN_PROJ), 10, &cfg)
            .await
            .expect("ppr_search_with_config");
        let ranked: Vec<String> = hits
            .iter()
            .filter_map(|h| id_map.get(&h.node_id).cloned())
            .collect();
        assert!(!ranked.is_empty(), "case `{}`: пустая выдача", case.query);
        assert!(
            !ranked.iter().any(|r| r == GRAPH_GOLDEN_SUPERSEDED_ID),
            "SUPERSEDED узел просочился в выдачу для `{}`: {:?}",
            case.query,
            ranked
        );

        let expected: HashSet<&str> = case.expect_keys.iter().map(|s| s.as_str()).collect();
        let hits10 = ranked
            .iter()
            .take(10)
            .filter(|r| expected.contains(r.as_str()))
            .count();
        assert_eq!(
            hits10,
            expected.len(),
            "case `{}` ({}): ожидались {:?}, выдача: {:?}",
            case.query,
            case.note,
            case.expect_keys,
            ranked
        );
    }
}

#[tokio::test]
async fn eval_graph_golden_passes_adr13_gate() {
    let rep = eval_graph_golden(&PprWeightsConfig::default())
        .await
        .expect("eval_graph_golden");
    assert_eq!(rep["cases"].as_u64(), Some(24));
    assert_eq!(rep["superseded_leaked"].as_u64(), Some(0));
    assert!(
        rep["multi_hop_recall_at_10"].as_f64().unwrap_or(0.0) >= 0.85,
        "rep={rep}"
    );
    assert!(rep["p95_ms"].as_f64().unwrap_or(999.0) <= 50.0, "rep={rep}");
    assert_eq!(rep["gate_pass"].as_bool(), Some(true), "rep={rep}");
}
