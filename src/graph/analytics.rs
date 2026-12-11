use rusqlite::{params, Connection, Result};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet, VecDeque};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GodNodeInfo {
    pub node_id: String,
    pub label: String,
    pub node_type: String,
    pub file_path: Option<String>,
    pub in_degree: usize,
    pub out_degree: usize,
    pub total_degree: usize,
    pub description: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AffectedNode {
    pub id: i64,
    pub node_id: String,
    pub label: String,
    pub node_type: String,
    pub file_path: Option<String>,
    pub depth: usize,
    pub edge_label: String,
    /// Ф39.3: происхождение ребра (M8) — RESOLVED/EXTRACTED/'ast'/INFERRED.
    pub provenance: String,
    pub is_god_node: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub enum RiskLevel {
    Low,
    Medium,
    High,
}

impl std::fmt::Display for RiskLevel {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            RiskLevel::Low => write!(f, "🟢 LOW"),
            RiskLevel::Medium => write!(f, "🟡 MEDIUM"),
            RiskLevel::High => write!(f, "🔴 HIGH"),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AffectedTest {
    pub label: String,
    pub file_path: Option<String>,
}

/// Ф80.3: узел обоснования (`Rationale`, ребро `EXPLAINS`), защищающий критические
/// workaround-ы и инварианты при рефакторинге / Ponytail Minimality Review.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RationaleNote {
    pub node_id: String,
    pub label: String,
    pub description: String,
    pub file_path: Option<String>,
    pub line_start: Option<i64>,
    pub explains_label: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ImpactReport {
    pub target_symbol: String,
    pub target_file: Option<String>,
    pub target_type: Option<String>,
    pub max_depth: usize,
    pub affected_nodes: Vec<AffectedNode>,
    /// 71.6: затронутые тесты (обратные CALLS из kind_detail='test') —
    /// агент сразу видит, что прогонять после правки.
    pub affected_tests: Vec<AffectedTest>,
    /// Ф80.3: обоснования (`// WHY:`, `// SAFETY:`, `// INVARIANT:`, `ADR-N`)
    /// на целевом и затронутых символах.
    #[serde(default)]
    pub rationales: Vec<RationaleNote>,
    pub risk_level: RiskLevel,
    pub risk_factors: Vec<String>,
    pub markdown_summary: String,
}

/// Ф81.2: парный файл по `CO_CHANGES_WITH`, который обычно меняется вместе с
/// файлом из диффа, но отсутствует в текущем PR/диффе.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ForgottenCoChange {
    pub changed_file: String,
    pub partner_file: String,
    pub confidence: f64,
}

/// Ф81.2: агрегированный blast-radius отчёт по git diff (`project_pr_impact`).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PrImpactReport {
    pub base_ref: String,
    pub head_ref: String,
    pub changed_files: Vec<String>,
    pub changed_symbols: Vec<String>,
    pub affected_nodes: Vec<AffectedNode>,
    pub affected_tests: Vec<AffectedTest>,
    pub forgotten_cochanges: Vec<ForgottenCoChange>,
    pub rationales: Vec<RationaleNote>,
    pub risk_level: RiskLevel,
    pub risk_factors: Vec<String>,
    pub markdown_summary: String,
    pub mermaid_diagram: String,
}

/// Ф81.2: строгая валидация git-ref (защита от аргумент-инъекций `--...` и спецсимволов).
pub fn validate_git_ref(r: &str) -> anyhow::Result<()> {
    let trimmed = r.trim();
    if trimmed.is_empty() || trimmed.len() > 256 {
        anyhow::bail!("некорректный git-ref (пустой или слишком длинный): {r:?}");
    }
    if trimmed.starts_with('-') {
        anyhow::bail!("git-ref не может начинаться с '-': {trimmed}");
    }
    if trimmed.contains("..") || trimmed.contains("@{") || trimmed.ends_with('/') {
        anyhow::bail!("запрещённая последовательность в git-ref: {trimmed}");
    }
    if !trimmed
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '/' | '~' | '^' | '+' | '-'))
    {
        anyhow::bail!("недопустимые символы в git-ref: {trimmed}");
    }
    Ok(())
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CircularDependency {
    pub nodes: Vec<String>,
    pub length: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ComponentMetrics {
    pub component: String,
    pub afferent_ca: usize,
    pub efferent_ce: usize,
    pub instability: f32,
    pub category: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProjectReport {
    pub project_id: String,
    pub project_name: String,
    pub root_path: String,
    pub total_nodes: usize,
    pub total_edges: usize,
    pub god_nodes: Vec<GodNodeInfo>,
    pub node_types_count: HashMap<String, usize>,
    pub top_dependencies: Vec<(String, usize)>,
    pub circular_dependencies: Vec<CircularDependency>,
    pub component_metrics: Vec<ComponentMetrics>,
    pub markdown_summary: String,
}

pub struct GraphAnalytics;

impl GraphAnalytics {
    /// Вычисляет степень связности узлов и маркирует «узлы-боги» (God Nodes) в SQLite.
    pub fn update_god_nodes(conn: &Connection, project_id: &str) -> Result<Vec<GodNodeInfo>> {
        // 1. Сбрасываем старые god nodes для проекта
        conn.execute(
            "UPDATE graph_nodes SET is_god_node = 0 WHERE project_id = ?1",
            params![project_id],
        )?;

        // 2. Считаем in-degree и out-degree для каждого узла
        let mut degree_map: HashMap<i64, (usize, usize)> = HashMap::new(); // pk -> (in_degree, out_degree)

        let mut stmt = conn.prepare(
            r#"
            SELECT source_id, target_id 
            FROM graph_edges 
            WHERE project_id = ?1 AND (deleted_at IS NULL OR deleted_at = '')
            "#,
        )?;

        let rows = stmt.query_map(params![project_id], |r| {
            Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?))
        })?;

        for edge in rows {
            let (src, dst) = edge?;
            degree_map.entry(src).or_insert((0, 0)).1 += 1;
            degree_map.entry(dst).or_insert((0, 0)).0 += 1;
        }

        if degree_map.is_empty() {
            return Ok(Vec::new());
        }

        // Собираем узлы с их общим degree
        let mut node_scores: Vec<(i64, usize, usize, usize)> = degree_map
            .into_iter()
            .map(|(pk, (in_deg, out_deg))| (pk, in_deg, out_deg, in_deg + out_deg))
            .collect();

        node_scores.sort_by_key(|b| std::cmp::Reverse(b.3));

        // Ф53.1 (PLAN_v1.7): инфраструктурные узлы-хабы (пакеты, образы,
        // CSS-классы) исключаются из кандидатов в god nodes — их большая
        // in-degree «выдавила» бы реальные функции из отчёта.
        const INFRA_GOD_EXCLUDE: &[&str] = &["ExternalPackage", "BaseImage", "CssClass"];
        let mut type_stmt = conn.prepare(
            "SELECT id, node_type FROM graph_nodes WHERE project_id = ?1 AND (deleted_at IS NULL OR deleted_at = '')",
        )?;
        let node_types: HashMap<i64, String> = type_stmt
            .query_map(params![project_id], |r| {
                Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?))
            })?
            .filter_map(|r| r.ok())
            .collect();

        let candidates: Vec<_> = node_scores
            .into_iter()
            .filter(|(pk, ..)| {
                node_types
                    .get(pk)
                    .map(|t| !INFRA_GOD_EXCLUDE.contains(&t.as_str()))
                    .unwrap_or(true)
            })
            .collect();

        // Берем топ 10% или минимум топ-5 наиболее связанных узлов
        let top_count = (candidates.len() / 10).clamp(3, 20).min(candidates.len());
        let god_nodes_pks: Vec<i64> = candidates
            .iter()
            .take(top_count)
            .map(|(pk, ..)| *pk)
            .collect();
        let god_nodes_info_src = candidates;

        // Маркируем в базе
        for pk in &god_nodes_pks {
            conn.execute(
                "UPDATE graph_nodes SET is_god_node = 1 WHERE id = ?1",
                params![pk],
            )?;
        }

        // Загружаем подробную информацию о God Nodes
        let mut god_nodes_info = Vec::new();
        for (pk, in_deg, out_deg, total) in god_nodes_info_src.into_iter().take(top_count) {
            let mut q_stmt = conn.prepare(
                "SELECT node_id, label, node_type, file_path, description FROM graph_nodes WHERE id = ?1",
            )?;
            if let Ok(row) = q_stmt.query_row(params![pk], |r| {
                Ok(GodNodeInfo {
                    node_id: r.get(0)?,
                    label: r.get(1)?,
                    node_type: r.get(2)?,
                    file_path: r.get(3)?,
                    in_degree: in_deg,
                    out_degree: out_deg,
                    total_degree: total,
                    description: r.get(4)?,
                })
            }) {
                god_nodes_info.push(row);
            }
        }

        Ok(god_nodes_info)
    }

    /// Генерирует исчерпывающий архитектурный дайджест проекта.
    pub fn generate_project_report(conn: &Connection, project_id: &str) -> Result<ProjectReport> {
        let (name, root_path, tech_stack): (String, String, Option<String>) = conn.query_row(
            "SELECT name, root_path, tech_stack FROM projects WHERE id = ?1",
            params![project_id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )?;

        let god_nodes = Self::update_god_nodes(conn, project_id)?;

        let total_nodes: i64 = conn.query_row(
            "SELECT COUNT(*) FROM graph_nodes WHERE project_id = ?1 AND (deleted_at IS NULL OR deleted_at = '')",
            params![project_id],
            |r| r.get(0),
        ).unwrap_or(0);

        let total_edges: i64 = conn.query_row(
            "SELECT COUNT(*) FROM graph_edges WHERE project_id = ?1 AND (deleted_at IS NULL OR deleted_at = '')",
            params![project_id],
            |r| r.get(0),
        ).unwrap_or(0);

        // Распределение по типам узлов
        let mut node_types_count = HashMap::new();
        let mut type_stmt = conn.prepare(
            r#"
            SELECT node_type, COUNT(*) 
            FROM graph_nodes 
            WHERE project_id = ?1 AND (deleted_at IS NULL OR deleted_at = '')
            GROUP BY node_type
            "#,
        )?;
        let type_rows = type_stmt.query_map(params![project_id], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)? as usize))
        })?;
        for tr in type_rows {
            let (ntype, count) = tr?;
            node_types_count.insert(ntype, count);
        }

        // Топ внешних зависимостей / модулей
        let mut top_deps = Vec::new();
        let mut dep_stmt = conn.prepare(
            r#"
            SELECT target_id, COUNT(*) as cnt
            FROM graph_edges
            WHERE project_id = ?1 AND label = 'IMPORTS' AND (deleted_at IS NULL OR deleted_at = '')
            GROUP BY target_id
            ORDER BY cnt DESC
            LIMIT 10
            "#,
        )?;
        let dep_rows = dep_stmt.query_map(params![project_id], |r| {
            Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)? as usize))
        })?;
        for dr in dep_rows {
            let (target_pk, cnt) = dr?;
            if let Ok(label) = conn.query_row(
                "SELECT label FROM graph_nodes WHERE id = ?1",
                params![target_pk],
                |r| r.get::<_, String>(0),
            ) {
                top_deps.push((label, cnt));
            }
        }

        let circular_dependencies = Self::find_circular_dependencies(conn, project_id)?;
        let component_metrics = Self::compute_coupling_metrics(conn, project_id)?;

        // Формируем Markdown дайджест
        let mut md = String::new();
        md.push_str(&format!(
            "# 🏛️ Архитектурный дайджест проекта: {}\n\n",
            name
        ));
        md.push_str(&format!("- **ID:** `{}`\n", project_id));
        md.push_str(&format!("- **Корневой путь:** `{}`\n", root_path));
        if let Some(ts) = tech_stack {
            md.push_str(&format!("- **Стек технологий:** {}\n", ts));
        }
        md.push_str(&format!(
            "- **Узлов в графе:** {} | **Связей:** {}\n\n",
            total_nodes, total_edges
        ));

        md.push_str("## 👑 Ключевые архитектурные хабы (God Nodes)\n");
        md.push_str("Центральные структуры, модули и сервисы с максимальной связностью:\n\n");
        for gn in &god_nodes {
            let file_str = gn.file_path.as_deref().unwrap_or("внешний");
            md.push_str(&format!(
                "- **`{}`** (`{}`) — связей: {} (in: {}, out: {})\n  ↳ Файл: `{}`\n",
                gn.label, gn.node_type, gn.total_degree, gn.in_degree, gn.out_degree, file_str
            ));
        }

        md.push_str("\n## 📊 Компоненты кодовой базы\n");
        for (ntype, count) in &node_types_count {
            md.push_str(&format!("- **{}:** {}\n", ntype, count));
        }

        if !top_deps.is_empty() {
            md.push_str("\n## 📦 Наиболее используемые зависимости и модули\n");
            for (dep, cnt) in &top_deps {
                md.push_str(&format!("- `{}` (используется в {} местах)\n", dep, cnt));
            }
        }

        md.push_str("\n## 🔄 Циклические зависимости\n");
        if circular_dependencies.is_empty() {
            md.push_str("✅ Циклических зависимостей не обнаружено (архитектура ациклична).\n");
        } else {
            md.push_str("⚠️ **Обнаружены потенциально проблемные циклы:**\n");
            for (i, cd) in circular_dependencies.iter().take(5).enumerate() {
                md.push_str(&format!(
                    "{}. Длина {}: {}\n",
                    i + 1,
                    cd.length,
                    cd.nodes.join(" ➔ ")
                ));
            }
        }

        if !component_metrics.is_empty() {
            md.push_str("\n## 📐 Архитектурная стабильность компонентов (Роберт Мартин)\n");
            let top_stable: Vec<&ComponentMetrics> = component_metrics.iter().take(4).collect();
            let top_unstable: Vec<&ComponentMetrics> =
                component_metrics.iter().rev().take(4).collect();

            md.push_str("**Наиболее стабильные компоненты (Ядро, малый Instability I):**\n");
            for c in top_stable {
                md.push_str(&format!(
                    "- `{}`: I={:.2} (Ca={}, Ce={}) [{}]\n",
                    c.component, c.instability, c.afferent_ca, c.efferent_ce, c.category
                ));
            }
            md.push_str(
                "\n**Наиболее гибкие/нестабильные компоненты (Листья, высокий Instability I):**\n",
            );
            for c in top_unstable {
                md.push_str(&format!(
                    "- `{}`: I={:.2} (Ca={}, Ce={}) [{}]\n",
                    c.component, c.instability, c.afferent_ca, c.efferent_ce, c.category
                ));
            }
        }

        // Ф40.1: зоны (communities) — усиливает ralph_context/Ф27
        if let Ok(zones) = super::communities::detect_zones(conn, project_id, 3) {
            let section = super::communities::format_zones(&zones);
            if !section.is_empty() {
                md.push_str(&section);
            }
        }

        // Ф36.3: кандидаты в мёртвый код — in-degree 0 по usage-рёбрам, кроме entrypoints
        if let Ok(dead) = super::callpath::dead_code(conn, project_id) {
            if !dead.is_empty() {
                md.push_str("\n## Кандидаты в мёртвый код (Ф36)\n\n");
                md.push_str(&super::callpath::format_dead_code(&dead, 20));
            }
        }

        Ok(ProjectReport {
            project_id: project_id.to_string(),
            project_name: name,
            root_path,
            total_nodes: total_nodes as usize,
            total_edges: total_edges as usize,
            god_nodes,
            node_types_count,
            top_dependencies: top_deps,
            circular_dependencies,
            component_metrics,
            markdown_summary: md,
        })
    }

    /// Анализ радиуса изменений (Blast Radius) для функции, класса или файла.
    /// 71.6: `min_confidence` — фильтр рёбер по порогу доверия (дефолт 0.5
    /// включает эвристики виртуальных вызовов и co-change; 0.7+ — только
    /// точные RESOLVED/SYNTAX); в отчёт включается список затронутых тестов
    /// (TESTED_BY, kind_detail='test') и co-change-связи (GIT_HISTORY).
    pub fn analyze_impact(
        conn: &Connection,
        project_id: &str,
        symbol_or_path: &str,
        max_depth: usize,
        min_confidence: f64,
    ) -> Result<ImpactReport> {
        let max_depth = max_depth.clamp(1, 10);
        let min_confidence = min_confidence.clamp(0.0, 1.0);

        // 1. Поиск целевого узла
        let mut target_stmt = conn.prepare(
            r#"
            SELECT id, node_id, label, node_type, file_path, is_god_node
            FROM graph_nodes
            WHERE project_id = ?1
              AND (node_id = ?2 OR label = ?2 OR label LIKE ?3 OR file_path = ?2 OR file_path LIKE ?3)
              AND (deleted_at IS NULL OR deleted_at = '')
            ORDER BY 
              CASE 
                WHEN node_id = ?2 THEN 0
                WHEN label = ?2 THEN 1
                WHEN file_path = ?2 THEN 2
                ELSE 3
              END
            LIMIT 1
            "#,
        )?;

        let pattern = format!("%{}%", symbol_or_path);
        let target_node =
            target_stmt.query_row(params![project_id, symbol_or_path, pattern], |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, Option<String>>(4)?,
                    r.get::<_, i64>(5).unwrap_or(0) == 1,
                ))
            });

        let (target_pk, _target_nid, target_label, target_type, target_file, target_is_god) =
            match target_node {
                Ok(n) => n,
                Err(_) => {
                    return Ok(ImpactReport {
                    target_symbol: symbol_or_path.to_string(),
                    target_file: None,
                    target_type: None,
                    max_depth,
                    affected_nodes: Vec::new(),
                    affected_tests: Vec::new(),
                    rationales: Vec::new(),
                    risk_level: RiskLevel::Low,
                    risk_factors: vec!["Символ не найден в графе проекта.".to_string()],
                    markdown_summary: format!(
                        "# 💥 Анализ радиуса изменений (Blast Radius)\n\nСимвол или файл `{}` не найден в графе проекта `{}`.",
                        symbol_or_path, project_id
                    ),
                });
                }
            };

        // 2. BFS обход обратных связей (кто зависит от target)
        let mut visited: HashSet<i64> = HashSet::new();
        visited.insert(target_pk);

        let mut queue: VecDeque<(i64, usize)> = VecDeque::new();
        queue.push_back((target_pk, 0));

        let mut affected_nodes: Vec<AffectedNode> = Vec::new();

        let mut in_edge_stmt = conn.prepare(
            r#"
            SELECT e.source_id, e.label, n.node_id, n.label, n.node_type, n.file_path,
                   n.is_god_node, COALESCE(e.provenance, ''), COALESCE(e.confidence, 1.0)
            FROM graph_edges e
            JOIN graph_nodes n ON n.id = e.source_id
            WHERE e.target_id = ?1
              AND e.label != 'EXPLAINS'
              AND (e.deleted_at IS NULL OR e.deleted_at = '')
              AND (n.deleted_at IS NULL OR n.deleted_at = '')
              AND COALESCE(e.confidence, 1.0) >= ?2
            "#,
        )?;

        while let Some((current_pk, current_depth)) = queue.pop_front() {
            if current_depth >= max_depth {
                continue;
            }

            let rows = in_edge_stmt.query_map(params![current_pk, min_confidence], |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, String>(4)?,
                    r.get::<_, Option<String>>(5)?,
                    r.get::<_, i64>(6).unwrap_or(0) == 1,
                    r.get::<_, String>(7)?,
                ))
            })?;

            for r in rows {
                let (src_pk, edge_lbl, n_id, n_lbl, n_type, f_path, is_god, provenance) = r?;
                if !visited.contains(&src_pk) {
                    visited.insert(src_pk);
                    let next_depth = current_depth + 1;
                    affected_nodes.push(AffectedNode {
                        id: src_pk,
                        node_id: n_id,
                        label: n_lbl,
                        node_type: n_type,
                        file_path: f_path,
                        depth: next_depth,
                        edge_label: edge_lbl,
                        provenance,
                        is_god_node: is_god,
                    });
                    queue.push_back((src_pk, next_depth));
                }
            }
        }

        // 3. Вычисление факторов риска
        let mut risk_factors = Vec::new();
        if target_is_god {
            risk_factors
                .push("Целевой узел является ключевым архитектурным хабом (God Node)".to_string());
        }

        let god_nodes_affected: Vec<&AffectedNode> =
            affected_nodes.iter().filter(|n| n.is_god_node).collect();
        for gn in &god_nodes_affected {
            risk_factors.push(format!(
                "Затрагивает архитектурный хаб `{}` ({}) на глубине {}",
                gn.label, gn.node_type, gn.depth
            ));
        }

        if affected_nodes.len() > 10 {
            risk_factors.push(format!(
                "Критически широкий охват зависимостей: {} узлов",
                affected_nodes.len()
            ));
        } else if affected_nodes.len() > 4 {
            risk_factors.push(format!(
                "Умеренный радиус влияния: {} зависимых узлов",
                affected_nodes.len()
            ));
        }

        // 71.8: co-change связи (GIT_HISTORY) — временное зацепление файлов
        let co_changed: Vec<&AffectedNode> = affected_nodes
            .iter()
            .filter(|n| n.provenance == "GIT_HISTORY")
            .collect();
        if !co_changed.is_empty() {
            risk_factors.push(format!(
                "Временное зацепление (co-change): {} файлов менялись вместе с целевым по истории коммитов",
                co_changed.len()
            ));
        }

        // 71.6: затронутые тесты — TESTED_BY (обратные CALLS из kind_detail='test')
        let mut affected_tests: Vec<AffectedTest> = Vec::new();
        {
            let pks: Vec<i64> = affected_nodes.iter().map(|n| n.id).collect();
            for chunk in pks.chunks(500) {
                let placeholders = vec!["?"; chunk.len()].join(",");
                let sql = format!(
                    "SELECT label, file_path FROM graph_nodes
                     WHERE id IN ({placeholders}) AND kind_detail = 'test'
                       AND (deleted_at IS NULL OR deleted_at = '')"
                );
                let mut stmt = conn.prepare(&sql)?;
                let rows = stmt.query_map(rusqlite::params_from_iter(chunk), |r| {
                    Ok(AffectedTest {
                        label: r.get(0)?,
                        file_path: r.get(1)?,
                    })
                })?;
                for r in rows {
                    affected_tests.push(r?);
                }
            }
        }
        if !affected_tests.is_empty() {
            risk_factors.push(format!(
                "Затронуто тестов (TESTED_BY): {}",
                affected_tests.len()
            ));
        }

        // Ф80.3: Rationale-узлы (`EXPLAINS` → целевой или затронутые символы)
        let mut rationales: Vec<RationaleNote> = Vec::new();
        {
            let mut target_pks: Vec<i64> = Vec::with_capacity(affected_nodes.len() + 1);
            target_pks.push(target_pk);
            target_pks.extend(affected_nodes.iter().map(|n| n.id));
            let mut seen_rat: HashSet<String> = HashSet::new();
            for chunk in target_pks.chunks(500) {
                let placeholders = vec!["?"; chunk.len()].join(",");
                let sql = format!(
                    "SELECT r.node_id, r.label, COALESCE(r.description, ''), r.file_path, r.line_start, t.label \
                     FROM graph_edges e \
                     JOIN graph_nodes r ON r.id = e.source_id \
                     JOIN graph_nodes t ON t.id = e.target_id \
                     WHERE e.target_id IN ({placeholders}) \
                       AND e.label = 'EXPLAINS' \
                       AND r.node_type = 'Rationale' \
                       AND (e.deleted_at IS NULL OR e.deleted_at = '') \
                       AND (r.deleted_at IS NULL OR r.deleted_at = '')"
                );
                let mut stmt = conn.prepare(&sql)?;
                let rows = stmt.query_map(rusqlite::params_from_iter(chunk), |r| {
                    Ok(RationaleNote {
                        node_id: r.get(0)?,
                        label: r.get(1)?,
                        description: r.get(2)?,
                        file_path: r.get(3)?,
                        line_start: r.get(4)?,
                        explains_label: r.get(5)?,
                    })
                })?;
                for note in rows.flatten() {
                    if seen_rat.insert(note.node_id.clone()) {
                        rationales.push(note);
                    }
                }
            }
        }

        let risk_level =
            if target_is_god || !god_nodes_affected.is_empty() || affected_nodes.len() > 8 {
                RiskLevel::High
            } else if affected_nodes.len() > 2 {
                RiskLevel::Medium
            } else {
                RiskLevel::Low
            };

        // 4. Построение Markdown-отчета
        let mut md = String::new();
        md.push_str("# 💥 Анализ радиуса изменений (Blast Radius)\n\n");
        md.push_str(&format!(
            "- **Целевой символ:** `{}` [{}]\n",
            target_label, target_type
        ));
        if let Some(ref f) = target_file {
            md.push_str(&format!("- **Файл:** `{}`\n", f));
        }
        md.push_str(&format!("- **Уровень риска:** {}\n", risk_level));
        md.push_str(&format!(
            "- **Затронутых зависимых узлов:** {}\n",
            affected_nodes.len()
        ));
        md.push_str(&format!("- **Глубина обхода графа:** {}\n\n", max_depth));

        if !risk_factors.is_empty() {
            md.push_str("### ⚠️ Факторы риска:\n");
            for rf in &risk_factors {
                md.push_str(&format!("- {}\n", rf));
            }
            md.push('\n');
        }

        if affected_nodes.is_empty() {
            md.push_str("✅ Зависимых компонентов не обнаружено. Символ изолирован или является конечным потребителем.\n");
        } else {
            md.push_str("### 🌳 Дерево затронутых компонентов:\n\n");
            let mut by_depth: HashMap<usize, Vec<&AffectedNode>> = HashMap::new();
            for n in &affected_nodes {
                by_depth.entry(n.depth).or_default().push(n);
            }
            for d in 1..=max_depth {
                if let Some(nodes) = by_depth.get(&d) {
                    md.push_str(&format!(
                        "**Уровень {} ({}):**\n",
                        d,
                        if d == 1 {
                            "Прямые потребители"
                        } else {
                            "Косвенное влияние"
                        }
                    ));
                    for n in nodes {
                        let loc = n.file_path.as_deref().unwrap_or("-");
                        let god_mark = if n.is_god_node { " [👑 GodNode]" } else { "" };
                        let prov_mark = match n.provenance.as_str() {
                            "GIT_HISTORY" => " [⏱ co-change]",
                            "HEURISTIC" => " [~ виртуальный вызов]",
                            _ => "",
                        };
                        md.push_str(&format!(
                            "- `{}` [{}] ({}) через `{}`{}{}\n",
                            n.label, n.node_type, loc, n.edge_label, god_mark, prov_mark
                        ));
                    }
                    md.push('\n');
                }
            }

            // 71.6: TESTED_BY — что прогонять после правки
            if !affected_tests.is_empty() {
                md.push_str("### 🧪 Затронутые тесты (TESTED_BY) — прогнать после правки:\n\n");
                for t in &affected_tests {
                    let loc = t.file_path.as_deref().unwrap_or("-");
                    md.push_str(&format!("- `{}` ({})\n", t.label, loc));
                }
                md.push('\n');
            }

            md.push_str("### 🛡️ Рекомендации перед изменением:\n");
            match risk_level {
                RiskLevel::High => {
                    md.push_str("- ❗ Обязательно согласуйте интерфейс перед рефакторингом.\n");
                    md.push_str("- Запустите полный тестовый сьют затронутых модулей.\n");
                    md.push_str("- Не меняйте публичные сигнатуры без обратной совместимости.\n");
                }
                RiskLevel::Medium => {
                    md.push_str("- Проверьте вызовы прямых потребителей (Уровень 1).\n");
                    md.push_str("- Напишите или обновите модульные тесты для зависимых функций.\n");
                }
                RiskLevel::Low => {
                    md.push_str("- Локальное изменение с минимальным риском регрессии.\n");
                }
            }
        }

        // Ф80.3: Обоснования (`Rationale` / `EXPLAINS`) показываем даже для изолированных символов
        if !rationales.is_empty() {
            md.push_str("\n### 💡 Обоснования (Rationale — не удалять без проверки):\n\n");
            for r in &rationales {
                let loc = match (&r.file_path, r.line_start) {
                    (Some(f), Some(l)) => format!("{f}:{l}"),
                    (Some(f), None) => f.clone(),
                    _ => "-".to_string(),
                };
                md.push_str(&format!(
                    "- `{}` ({loc}) → объясняет `{}`: {}\n",
                    r.label, r.explains_label, r.description
                ));
            }
        }

        Ok(ImpactReport {
            target_symbol: target_label,
            target_file,
            target_type: Some(target_type),
            max_depth,
            affected_nodes,
            affected_tests,
            rationales,
            risk_level,
            risk_factors,
            markdown_summary: md,
        })
    }

    /// Ф81.2: единый PR blast-radius отчёт по `git diff --name-only <base>..<head>`.
    /// Агрегирует `analyze_impact`, `TESTED_BY`, забытые парные файлы (`CO_CHANGES_WITH`
    /// двунаправленно) и `Rationale`-обоснования, а также строит Mermaid `flowchart LR`.
    pub fn analyze_pr_impact(
        conn: &Connection,
        project_id: &str,
        root_path: &str,
        base_ref: &str,
        head_ref: &str,
        min_confidence: f64,
    ) -> anyhow::Result<PrImpactReport> {
        let base_ref = base_ref.trim();
        let head_ref = head_ref.trim();
        validate_git_ref(base_ref)?;
        validate_git_ref(head_ref)?;
        let min_confidence = min_confidence.clamp(0.0, 1.0);

        // Windows verbatim-префикс (`\\?\` / `//?/`) git -C не понимает
        let root_norm = root_path.replace('\\', "/");
        let root_clean = root_norm
            .strip_prefix("//?/")
            .unwrap_or(&root_norm)
            .to_string();

        let range = format!("{base_ref}..{head_ref}");
        let output = std::process::Command::new("git")
            .args(["-C", &root_clean, "diff", "--name-only", &range, "--"])
            .output()
            .map_err(|e| anyhow::anyhow!("не удалось запустить git diff: {e}"))?;

        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            anyhow::bail!("git diff {range} завершился с ошибкой: {}", stderr.trim());
        }

        let mut changed_files: Vec<String> = String::from_utf8_lossy(&output.stdout)
            .lines()
            .map(|l| l.trim().replace('\\', "/"))
            .filter(|l| !l.is_empty())
            .collect();
        changed_files.sort();
        changed_files.dedup();

        if changed_files.is_empty() {
            let md = format!(
                "# 🔍 PR Impact ({base_ref}..{head_ref})\n\n\
                 - **Уровень риска:** {}\n\
                 - **Изменённых файлов:** 0\n\n\
                 ✅ В диапазоне `{base_ref}..{head_ref}` изменений файлов не обнаружено.",
                RiskLevel::Low
            );
            let mermaid = "```mermaid\nflowchart LR\n  empty[\"No changed files\"]\n```".to_string();
            return Ok(PrImpactReport {
                base_ref: base_ref.to_string(),
                head_ref: head_ref.to_string(),
                changed_files,
                changed_symbols: Vec::new(),
                affected_nodes: Vec::new(),
                affected_tests: Vec::new(),
                forgotten_cochanges: Vec::new(),
                rationales: Vec::new(),
                risk_level: RiskLevel::Low,
                risk_factors: Vec::new(),
                markdown_summary: md,
                mermaid_diagram: mermaid,
            });
        }

        let changed_set: HashSet<String> = changed_files.iter().cloned().collect();
        let sym_types_sql = crate::graph::callpath::SYMBOL_TYPES
            .iter()
            .map(|t| format!("'{t}'"))
            .collect::<Vec<_>>()
            .join(",");

        // 1. Собираем символы и File-узлы изменённых файлов
        let mut target_targets: Vec<(i64, String, String, String)> = Vec::new(); // (pk, node_id, label, file_path)
        let mut changed_symbols: Vec<String> = Vec::new();
        let mut target_pks: HashSet<i64> = HashSet::new();

        for rel in &changed_files {
            let sym_sql = format!(
                "SELECT id, node_id, label FROM graph_nodes \
                 WHERE project_id = ?1 AND file_path = ?2 \
                   AND node_type IN ({sym_types_sql}) \
                   AND (deleted_at IS NULL OR deleted_at = '') \
                 ORDER BY line_start"
            );
            let mut stmt = conn.prepare(&sym_sql)?;
            let rows = stmt.query_map(params![project_id, rel], |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                ))
            })?;
            for row in rows {
                let (pk, nid, lbl) = row?;
                if target_pks.insert(pk) {
                    changed_symbols.push(format!("{lbl} ({rel})"));
                    target_targets.push((pk, nid, lbl, rel.clone()));
                }
            }

            // Также учитываем File-узел (для file-level IMPORTS / EXPLAINS)
            let mut fstmt = conn.prepare(
                "SELECT id, node_id, label FROM graph_nodes \
                 WHERE project_id = ?1 AND node_type = 'File' \
                   AND (file_path = ?2 OR node_id = ?3) \
                   AND (deleted_at IS NULL OR deleted_at = '') \
                 LIMIT 1",
            )?;
            let file_nid = format!("file:{rel}");
            if let Ok((pk, nid, lbl)) = fstmt.query_row(params![project_id, rel, file_nid], |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                ))
            }) {
                if target_pks.insert(pk) {
                    target_targets.push((pk, nid, lbl, rel.clone()));
                }
            }
        }

        // 2. Агрегируем analyze_impact (глубина 2) с дедупликацией
        let mut affected_by_id: HashMap<i64, AffectedNode> = HashMap::new();
        let mut affected_edge_links: Vec<(i64, String, String)> = Vec::new(); // (affected_pk, edge_label, target_file)
        let mut tests_seen: HashSet<(String, Option<String>)> = HashSet::new();
        let mut affected_tests: Vec<AffectedTest> = Vec::new();
        let mut rat_seen: HashSet<String> = HashSet::new();
        let mut rationales: Vec<RationaleNote> = Vec::new();
        let mut any_high = false;
        let mut risk_factors: Vec<String> = Vec::new();
        let mut risk_seen: HashSet<String> = HashSet::new();

        for (_pk, nid, _lbl, target_file) in &target_targets {
            let rep = Self::analyze_impact(conn, project_id, nid, 2, min_confidence)?;
            if rep.risk_level == RiskLevel::High {
                any_high = true;
            }
            for n in rep.affected_nodes {
                if target_pks.contains(&n.id) {
                    continue;
                }
                if n.depth == 1 {
                    affected_edge_links.push((n.id, n.edge_label.clone(), target_file.clone()));
                }
                affected_by_id
                    .entry(n.id)
                    .and_modify(|existing| {
                        if n.depth < existing.depth {
                            *existing = n.clone();
                        }
                    })
                    .or_insert(n);
            }
            for t in rep.affected_tests {
                if tests_seen.insert((t.label.clone(), t.file_path.clone())) {
                    affected_tests.push(t);
                }
            }
            for r in rep.rationales {
                if rat_seen.insert(r.node_id.clone()) {
                    rationales.push(r);
                }
            }
        }

        let mut affected_nodes: Vec<AffectedNode> = affected_by_id.into_values().collect();
        affected_nodes.sort_by(|a, b| {
            a.depth
                .cmp(&b.depth)
                .then_with(|| b.is_god_node.cmp(&a.is_god_node))
                .then_with(|| a.label.cmp(&b.label))
        });

        // 3. Двунаправленный поиск забытых парных файлов (CO_CHANGES_WITH)
        let mut cochange_map: HashMap<(String, String), f64> = HashMap::new();
        {
            let mut stmt = conn.prepare(
                "SELECT a.file_path, b.file_path, COALESCE(e.confidence, 0.5) \
                 FROM graph_edges e \
                 JOIN graph_nodes a ON a.id = e.source_id \
                 JOIN graph_nodes b ON b.id = e.target_id \
                 WHERE e.project_id = ?1 \
                   AND e.label = 'CO_CHANGES_WITH' \
                   AND (e.deleted_at IS NULL OR e.deleted_at = '') \
                   AND (a.deleted_at IS NULL OR a.deleted_at = '') \
                   AND (b.deleted_at IS NULL OR b.deleted_at = '') \
                   AND a.file_path IS NOT NULL AND b.file_path IS NOT NULL \
                   AND COALESCE(e.confidence, 0.5) >= ?2",
            )?;
            let rows = stmt.query_map(params![project_id, min_confidence], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, f64>(2)?,
                ))
            })?;
            for row in rows {
                let (fp_a, fp_b, conf) = row?;
                let a_in = changed_set.contains(&fp_a);
                let b_in = changed_set.contains(&fp_b);
                if a_in && !b_in {
                    cochange_map
                        .entry((fp_a, fp_b))
                        .and_modify(|c| {
                            if conf > *c {
                                *c = conf;
                            }
                        })
                        .or_insert(conf);
                } else if b_in && !a_in {
                    cochange_map
                        .entry((fp_b, fp_a))
                        .and_modify(|c| {
                            if conf > *c {
                                *c = conf;
                            }
                        })
                        .or_insert(conf);
                }
            }
        }
        let mut forgotten_cochanges: Vec<ForgottenCoChange> = cochange_map
            .into_iter()
            .map(|((changed_file, partner_file), confidence)| ForgottenCoChange {
                changed_file,
                partner_file,
                confidence,
            })
            .collect();
        forgotten_cochanges.sort_by(|a, b| {
            b.confidence
                .partial_cmp(&a.confidence)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| a.partner_file.cmp(&b.partner_file))
        });

        // 4. Риск-факторы и итоговый уровень риска
        let god_affected: Vec<&AffectedNode> =
            affected_nodes.iter().filter(|n| n.is_god_node).collect();
        for gn in &god_affected {
            let f = format!(
                "Затрагивает архитектурный хаб `{}` ({}) на глубине {}",
                gn.label, gn.node_type, gn.depth
            );
            if risk_seen.insert(f.clone()) {
                risk_factors.push(f);
            }
        }
        if !forgotten_cochanges.is_empty() {
            let f = format!(
                "Забытые парные файлы (CO_CHANGES_WITH вне diff): {}",
                forgotten_cochanges.len()
            );
            if risk_seen.insert(f.clone()) {
                risk_factors.push(f);
            }
        }
        if !affected_tests.is_empty() {
            let f = format!("Затронуто тестов (TESTED_BY): {}", affected_tests.len());
            if risk_seen.insert(f.clone()) {
                risk_factors.push(f);
            }
        }
        if affected_nodes.len() > 8 {
            let f = format!(
                "Широкий blast radius PR: {} зависимых узлов",
                affected_nodes.len()
            );
            if risk_seen.insert(f.clone()) {
                risk_factors.push(f);
            }
        }

        let risk_level = if any_high
            || !god_affected.is_empty()
            || affected_nodes.len() > 8
            || forgotten_cochanges.iter().any(|c| c.confidence >= 0.8)
        {
            RiskLevel::High
        } else if affected_nodes.len() > 2 || !forgotten_cochanges.is_empty() {
            RiskLevel::Medium
        } else {
            RiskLevel::Low
        };

        // 5. Mermaid flowchart LR
        let mermaid_diagram = {
            use crate::graph::callpath::escape_mermaid_label;
            let mut m = vec!["```mermaid".to_string(), "flowchart LR".to_string()];
            let mut file_aliases: HashMap<String, String> = HashMap::new();
            for (idx, f) in changed_files.iter().enumerate() {
                let alias = format!("c{idx}");
                m.push(format!(
                    "  {alias}[\"changed: {}\"]",
                    escape_mermaid_label(f)
                ));
                file_aliases.insert(f.clone(), alias);
            }
            let mut aff_aliases: HashMap<i64, String> = HashMap::new();
            for (idx, n) in affected_nodes.iter().take(20).enumerate() {
                let alias = format!("a{idx}");
                let loc = n.file_path.as_deref().unwrap_or("-");
                m.push(format!(
                    "  {alias}[\"{} ({loc})\"]",
                    escape_mermaid_label(&n.label)
                ));
                aff_aliases.insert(n.id, alias);
            }
            let mut edges_seen: HashSet<(String, String, String)> = HashSet::new();
            for (aff_pk, edge_lbl, target_file) in &affected_edge_links {
                if let (Some(a_alias), Some(c_alias)) =
                    (aff_aliases.get(aff_pk), file_aliases.get(target_file))
                {
                    let e = escape_mermaid_label(edge_lbl);
                    if edges_seen.insert((a_alias.clone(), e.clone(), c_alias.clone())) {
                        m.push(format!("  {a_alias} -->|{e}| {c_alias}"));
                    }
                }
            }
            for (idx, fc) in forgotten_cochanges.iter().take(15).enumerate() {
                let f_alias = format!("f{idx}");
                m.push(format!(
                    "  {f_alias}[\"forgotten: {}\"]",
                    escape_mermaid_label(&fc.partner_file)
                ));
                if let Some(c_alias) = file_aliases.get(&fc.changed_file) {
                    m.push(format!(
                        "  {c_alias} -.->|CO_CHANGES_WITH {:.2}| {f_alias}",
                        fc.confidence
                    ));
                }
            }
            m.push("```".to_string());
            m.join("\n")
        };

        // 6. Компактный Markdown-отчёт
        let mut md = String::new();
        md.push_str(&format!("# 🔍 PR Impact (`{base_ref}..{head_ref}`)\n\n"));
        md.push_str(&format!("- **Уровень риска:** {risk_level}\n"));
        md.push_str(&format!("- **Изменённых файлов:** {}\n", changed_files.len()));
        md.push_str(&format!(
            "- **Изменённых символов в графе:** {}\n",
            changed_symbols.len()
        ));
        md.push_str(&format!(
            "- **Затронутых зависимых узлов:** {}\n",
            affected_nodes.len()
        ));
        md.push_str(&format!(
            "- **Обязательных тестов (TESTED_BY):** {}\n",
            affected_tests.len()
        ));
        md.push_str(&format!(
            "- **Забытых парных файлов (CO_CHANGES_WITH):** {}\n\n",
            forgotten_cochanges.len()
        ));

        if !risk_factors.is_empty() {
            md.push_str("### ⚠️ Факторы риска\n");
            for rf in &risk_factors {
                md.push_str(&format!("- {rf}\n"));
            }
            md.push('\n');
        }

        md.push_str("### 📝 Изменённые файлы\n");
        for f in &changed_files {
            md.push_str(&format!("- `{f}`\n"));
        }
        md.push('\n');

        if !affected_nodes.is_empty() {
            md.push_str("### 🌳 Затронутые компоненты\n");
            for n in affected_nodes.iter().take(30) {
                let loc = n.file_path.as_deref().unwrap_or("-");
                let god = if n.is_god_node { " [👑 GodNode]" } else { "" };
                md.push_str(&format!(
                    "- `{}` [{}] ({loc}) — `{}` (d={}){god}\n",
                    n.label, n.node_type, n.edge_label, n.depth
                ));
            }
            if affected_nodes.len() > 30 {
                md.push_str(&format!("… ещё {}\n", affected_nodes.len() - 30));
            }
            md.push('\n');
        }

        if !forgotten_cochanges.is_empty() {
            md.push_str("### ⏱ Забытые парные файлы (CO_CHANGES_WITH — нет в diff!)\n");
            for fc in &forgotten_cochanges {
                md.push_str(&format!(
                    "- `{}` ← обычно меняется вместе с `{}` (conf={:.2})\n",
                    fc.partner_file, fc.changed_file, fc.confidence
                ));
            }
            md.push('\n');
        }

        if !affected_tests.is_empty() {
            md.push_str("### 🧪 Тесты к прогону (TESTED_BY)\n");
            for t in &affected_tests {
                let loc = t.file_path.as_deref().unwrap_or("-");
                md.push_str(&format!("- `{}` ({loc})\n", t.label));
            }
            md.push('\n');
        }

        if !rationales.is_empty() {
            md.push_str("### 💡 Обоснования (Rationale — не удалять без проверки)\n");
            for r in &rationales {
                let loc = match (&r.file_path, r.line_start) {
                    (Some(f), Some(l)) => format!("{f}:{l}"),
                    (Some(f), None) => f.clone(),
                    _ => "-".to_string(),
                };
                md.push_str(&format!(
                    "- `{}` ({loc}) → объясняет `{}`: {}\n",
                    r.label, r.explains_label, r.description
                ));
            }
        }

        Ok(PrImpactReport {
            base_ref: base_ref.to_string(),
            head_ref: head_ref.to_string(),
            changed_files,
            changed_symbols,
            affected_nodes,
            affected_tests,
            forgotten_cochanges,
            rationales,
            risk_level,
            risk_factors,
            markdown_summary: md,
            mermaid_diagram,
        })
    }

    /// Детектор циклических зависимостей алгоритмом Тарьяна (Tarjan's SCC).
    pub fn find_circular_dependencies(
        conn: &Connection,
        project_id: &str,
    ) -> Result<Vec<CircularDependency>> {
        let mut node_stmt = conn.prepare(
            r#"
            SELECT id, label, file_path
            FROM graph_nodes
            WHERE project_id = ?1 AND (deleted_at IS NULL OR deleted_at = '')
            "#,
        )?;
        let node_rows = node_stmt.query_map(params![project_id], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, Option<String>>(2)?,
            ))
        })?;

        let mut node_labels: HashMap<i64, String> = HashMap::new();
        for nr in node_rows {
            let (pk, lbl, fpath) = nr?;
            let display = if let Some(f) = fpath {
                format!("{} ({})", lbl, f)
            } else {
                lbl
            };
            node_labels.insert(pk, display);
        }

        let mut adj: HashMap<i64, Vec<i64>> = HashMap::new();
        let mut edge_stmt = conn.prepare(
            r#"
            SELECT source_id, target_id
            FROM graph_edges
            WHERE project_id = ?1 AND (deleted_at IS NULL OR deleted_at = '')
            "#,
        )?;
        let edge_rows = edge_stmt.query_map(params![project_id], |r| {
            Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?))
        })?;
        for er in edge_rows {
            let (src, dst) = er?;
            adj.entry(src).or_default().push(dst);
        }

        struct TarjanContext<'a> {
            adj: &'a HashMap<i64, Vec<i64>>,
            indices: HashMap<i64, usize>,
            lowlinks: HashMap<i64, usize>,
            on_stack: HashSet<i64>,
            stack: Vec<i64>,
            index: usize,
            sccs: Vec<Vec<i64>>,
        }

        impl<'a> TarjanContext<'a> {
            fn strongconnect(&mut self, v: i64) {
                self.indices.insert(v, self.index);
                self.lowlinks.insert(v, self.index);
                self.index += 1;
                self.stack.push(v);
                self.on_stack.insert(v);

                if let Some(neighbors) = self.adj.get(&v) {
                    for &w in neighbors {
                        if !self.indices.contains_key(&w) {
                            self.strongconnect(w);
                            let v_low = self.lowlinks[&v];
                            let w_low = self.lowlinks[&w];
                            self.lowlinks.insert(v, v_low.min(w_low));
                        } else if self.on_stack.contains(&w) {
                            let v_low = self.lowlinks[&v];
                            let w_idx = self.indices[&w];
                            self.lowlinks.insert(v, v_low.min(w_idx));
                        }
                    }
                }

                if self.lowlinks[&v] == self.indices[&v] {
                    let mut scc = Vec::new();
                    while let Some(w) = self.stack.pop() {
                        self.on_stack.remove(&w);
                        scc.push(w);
                        if w == v {
                            break;
                        }
                    }
                    let is_cycle = if scc.len() > 1 {
                        true
                    } else if scc.len() == 1 {
                        self.adj
                            .get(&scc[0])
                            .map(|nbrs| nbrs.contains(&scc[0]))
                            .unwrap_or(false)
                    } else {
                        false
                    };

                    if is_cycle {
                        self.sccs.push(scc);
                    }
                }
            }
        }

        let mut ctx = TarjanContext {
            adj: &adj,
            indices: HashMap::new(),
            lowlinks: HashMap::new(),
            on_stack: HashSet::new(),
            stack: Vec::new(),
            index: 0,
            sccs: Vec::new(),
        };

        for &node_id in node_labels.keys() {
            if !ctx.indices.contains_key(&node_id) {
                ctx.strongconnect(node_id);
            }
        }

        let mut circular_deps = Vec::new();
        for scc in ctx.sccs {
            let names: Vec<String> = scc
                .iter()
                .map(|id| {
                    node_labels
                        .get(id)
                        .cloned()
                        .unwrap_or_else(|| format!("node_{id}"))
                })
                .collect();
            let len = names.len();
            circular_deps.push(CircularDependency {
                nodes: names,
                length: len,
            });
        }

        circular_deps.sort_by_key(|b| std::cmp::Reverse(b.length));
        Ok(circular_deps)
    }

    /// Вычисляет метрики связанности и стабильности пакетов Роберта Мартина (Ca, Ce, I).
    pub fn compute_coupling_metrics(
        conn: &Connection,
        project_id: &str,
    ) -> Result<Vec<ComponentMetrics>> {
        let mut stmt = conn.prepare(
            r#"
            SELECT src.file_path, dst.file_path
            FROM graph_edges e
            JOIN graph_nodes src ON src.id = e.source_id
            JOIN graph_nodes dst ON dst.id = e.target_id
            WHERE e.project_id = ?1
              AND src.file_path IS NOT NULL AND dst.file_path IS NOT NULL
              AND src.file_path != dst.file_path
              AND (e.deleted_at IS NULL OR e.deleted_at = '')
            "#,
        )?;

        let mut afferent: HashMap<String, HashSet<String>> = HashMap::new();
        let mut efferent: HashMap<String, HashSet<String>> = HashMap::new();
        let mut all_files: HashSet<String> = HashSet::new();

        let rows = stmt.query_map(params![project_id], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
        })?;

        for r in rows {
            let (src_file, dst_file) = r?;
            all_files.insert(src_file.clone());
            all_files.insert(dst_file.clone());

            efferent
                .entry(src_file.clone())
                .or_default()
                .insert(dst_file.clone());
            afferent.entry(dst_file).or_default().insert(src_file);
        }

        let mut metrics = Vec::new();
        for file in all_files {
            let ca = afferent.get(&file).map(|s| s.len()).unwrap_or(0);
            let ce = efferent.get(&file).map(|s| s.len()).unwrap_or(0);
            let total = ca + ce;
            let instability = if total == 0 {
                0.0
            } else {
                ce as f32 / total as f32
            };

            let category = if instability < 0.3 {
                "Стабильный (Ядро)".to_string()
            } else if instability <= 0.7 {
                "Сбалансированный".to_string()
            } else {
                "Нестабильный (Лист)".to_string()
            };

            metrics.push(ComponentMetrics {
                component: file,
                afferent_ca: ca,
                efferent_ce: ce,
                instability,
                category,
            });
        }

        metrics.sort_by(|a, b| {
            a.instability
                .partial_cmp(&b.instability)
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        Ok(metrics)
    }

    /// Сборка сжатого блока `<project_context>` для системного промпта агента.
    pub fn build_project_context(
        conn: &Connection,
        project_id: &str,
        task_query: Option<&str>,
    ) -> Result<String> {
        let report = Self::generate_project_report(conn, project_id)?;
        let mut ctx = String::new();
        ctx.push_str(&format!("<project_context id=\"{}\">\n", project_id));
        ctx.push_str(&format!(
            "Project: {} (Root: {})\n",
            report.project_name, report.root_path
        ));

        ctx.push_str("Core Architecture Hubs (God Nodes):\n");
        for gn in report.god_nodes.iter().take(8) {
            let loc = gn.file_path.as_deref().unwrap_or("");
            ctx.push_str(&format!(
                "- {} [{}] ({}) -> {} connections\n",
                gn.label, gn.node_type, loc, gn.total_degree
            ));
        }

        if let Some(query) = task_query {
            ctx.push_str(&format!("\nRelevant Subsystems for Task '{}':\n", query));
            // FTS поиск релевантных узлов проекта
            let mut stmt = conn.prepare(
                r#"
                SELECT label, node_type, file_path, description 
                FROM graph_nodes 
                WHERE project_id = ?1 AND (label LIKE ?2 OR description LIKE ?2)
                LIMIT 5
                "#,
            )?;
            let query_like = format!("%{}%", query);
            let rows = stmt.query_map(params![project_id, query_like], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, Option<String>>(2)?,
                    r.get::<_, Option<String>>(3)?,
                ))
            })?;
            for row in rows {
                let (lbl, ntype, fpath, desc) = row?;
                ctx.push_str(&format!(
                    "- {} [{}] in {:?}: {:?}\n",
                    lbl, ntype, fpath, desc
                ));
            }
        }

        ctx.push_str("</project_context>");
        Ok(ctx)
    }
}
