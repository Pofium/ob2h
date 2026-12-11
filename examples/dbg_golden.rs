fn main() {
    use ob2h::project::ast::{resolve_calls, AstScanResult};
    let embedded = ob2h::project::ast_golden::load_embedded().unwrap();
    for item in &embedded {
        let disp = ob2h::project::ast_backend::AstParserDispatcher::new();
        let mut res = AstScanResult::default();
        disp.parse_source(&item.spec.fixture, &item.source, &mut res);
        resolve_calls(&mut res);
        let missing_syms: Vec<_> = item
            .spec
            .required_symbols
            .iter()
            .filter(|s| !res.nodes.iter().any(|n| n.label == s.name && n.node_type == s.kind))
            .collect();
        let missing_calls: Vec<_> = item
            .spec
            .required_calls
            .iter()
            .filter(|c| {
                let from = res.nodes.iter().find(|n| n.label == c.from).map(|n| n.node_id.clone());
                let to = res.nodes.iter().find(|n| n.label == c.to).map(|n| n.node_id.clone());
                !matches!((&from, &to), (Some(f), Some(t)) if res.edges.iter().any(|e| &e.source_node_id == f && &e.target_node_id == t && e.label == "CALLS"))
            })
            .collect();
        println!(
            "{}: nodes={} callsites={} missing_syms={:?} missing_calls={:?}",
            item.spec.language,
            res.nodes.len(),
            res.call_sites.len(),
            missing_syms,
            missing_calls
        );
    }
}
