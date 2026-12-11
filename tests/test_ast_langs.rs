//! Тесты реестра языков/форматов AST-сканера (Ф47.5, PLAN_v1.7).
//! Новый формат (Ф48–Ф52) = запись в `LANGS` + фикстура в реестре +
//! минимальный тест ниже; инвариант консистентности проверяет всё автоматически.

use std::path::Path;

use ob2h::project::ast::{AstCodeExtractor, AstScanResult, LangSpec, LANGS};
use ob2h::project::watcher::is_code_file;

/// Хелпер: узел с указанной меткой есть в результате.
fn assert_has_node(res: &AstScanResult, label: &str) {
    assert!(
        res.nodes.iter().any(|n| n.label == label),
        "узел `{label}` не найден; есть: {:?}",
        res.nodes
            .iter()
            .map(|n| n.label.clone())
            .collect::<Vec<_>>()
    );
}

/// Хелпер: ребро с указанной меткой есть в результате.
fn assert_has_edge(res: &AstScanResult, label: &str) {
    assert!(
        res.edges.iter().any(|e| e.label == label),
        "ребро `{label}` не найдено; есть: {:?}",
        res.edges
            .iter()
            .map(|e| e.label.clone())
            .collect::<Vec<_>>()
    );
}

fn spec(name: &str) -> &'static LangSpec {
    LANGS
        .iter()
        .find(|s| s.name == name)
        .unwrap_or_else(|| panic!("спецификация `{name}` отсутствует в реестре LANGS"))
}

fn parse(name: &str, rel_path: &str) -> AstScanResult {
    let ex = AstCodeExtractor::new();
    let mut res = AstScanResult::default();
    ex.parse_file(rel_path, spec(name).fixture, &mut res);
    res
}

/// Инвариант консистентности реестра (Ф47.5): для каждого `LangSpec` parse_file
/// на минимальной фикстуре не паникует, даёт ≥1 узел `File` и создаёт узлы/рёбра
/// только из заявленных в реестре словарей; путь-образец матчится на свою же
/// спецификацию; фикстура видна вотчеру (единство обходчика и вотчера, Ф47.2).
#[test]
fn test_registry_consistency() {
    assert!(!LANGS.is_empty(), "реестр LANGS пуст");
    for s in LANGS {
        let rel_path = s
            .sample_rel_path()
            .unwrap_or_else(|| panic!("у спецификации `{}` нет пути-образца", s.name));

        let matched = LangSpec::for_path(&rel_path)
            .unwrap_or_else(|| panic!("for_path вернул None на пути-образце {rel_path}"));
        assert_eq!(
            matched.name, s.name,
            "путь-образец `{rel_path}` матчится на `{}`, а не на `{}`",
            matched.name, s.name
        );

        let mut res = AstScanResult::default();
        AstCodeExtractor::new().parse_file(&rel_path, s.fixture, &mut res);

        assert!(
            res.nodes.iter().any(|n| n.node_type == "File"),
            "{}: парсер не создал узел File",
            s.name
        );
        for n in &res.nodes {
            assert!(
                s.node_types.contains(&n.node_type.as_str()),
                "{}: узел типа `{}` вне словаря спецификации {:?}",
                s.name,
                n.node_type,
                s.node_types
            );
        }
        for e in &res.edges {
            assert!(
                s.edge_labels.contains(&e.label.as_str()),
                "{}: ребро `{}` вне словаря спецификации {:?}",
                s.name,
                e.label,
                s.edge_labels
            );
        }

        // Вотчер согласован с обходчиком: файл реестра триггерит рескан
        assert!(
            is_code_file(Path::new(&rel_path)),
            "{}: вотчер не видит файл `{}` из реестра",
            s.name,
            rel_path
        );
    }
}

/// for_path: расширения (в т.ч. Windows-разделители и регистр), не-исходники.
#[test]
fn test_for_path_matching() {
    assert_eq!(LangSpec::for_path("src/main.rs").unwrap().name, "rust");
    assert_eq!(LangSpec::for_path("a\\b\\mod.PY").unwrap().name, "python");
    assert_eq!(LangSpec::for_path("app.tsx").unwrap().name, "ts-js");
    assert_eq!(LangSpec::for_path("x.h").unwrap().name, "c-cpp");
    // не исходники
    assert!(LangSpec::for_path("README.md").is_none());
    assert!(LangSpec::for_path("Cargo.lock").is_none());
    assert!(LangSpec::for_path("data/store.db").is_none());
    assert!(LangSpec::for_path(".gitignore").is_none());
    // исключаемые каталоги не влияют на матчинг пути как таковой
    // (фильтрация каталогов — обязанность collect_files/вотчера)
    assert_eq!(
        LangSpec::for_path("vendor/pkg/lib.rs").unwrap().name,
        "rust"
    );
}

/// Единый SKIP_DIRS (Ф47.2) содержит согласованный набор каталогов.
#[test]
fn test_skip_dirs_content() {
    for d in [
        ".git", "target", "node_modules", "dist", "build", "venv", ".venv", "vendor", "data",
        "logs", "backups", "__pycache__",
    ] {
        assert!(
            ob2h::project::ast::SKIP_DIRS.contains(&d),
            "SKIP_DIRS не содержит `{d}`"
        );
    }
    assert!(
        !ob2h::project::ast::SKIP_DIRS.contains(&"src"),
        "SKIP_DIRS не должен исключать исходники"
    );
}

/// Вотчер: исключаемые каталоги отсекаются до матчинга расширения.
#[test]
fn test_watcher_skips_dirs() {
    assert!(!is_code_file(Path::new("target/debug/ob2h.rs")));
    assert!(!is_code_file(Path::new("node_modules/x/index.js")));
    assert!(!is_code_file(Path::new(".git/config")));
    assert!(!is_code_file(Path::new("logs/run.sh")));
    assert!(is_code_file(Path::new("src/lib.rs")));
}

// --- Минимальные семантические тесты по одному на спецификацию реестра ---

#[test]
fn test_spec_rust() {
    let res = parse("rust", "src/lib.rs");
    assert_has_node(&res, "Row");
    assert_has_node(&res, "Repo");
    assert_has_node(&res, "health");
    assert_has_edge(&res, "IMPORTS");
    assert_has_edge(&res, "DEFINES");
    assert_has_edge(&res, "ROUTE");
}

#[test]
fn test_spec_python() {
    let res = parse("python", "app/model.py");
    assert_has_node(&res, "User");
    assert_has_edge(&res, "IMPORTS");
    assert_has_edge(&res, "INHERITS");
    assert_has_edge(&res, "QUERIES_TABLE");
    assert_has_edge(&res, "ROUTE");
}

#[test]
fn test_spec_ts_js() {
    let res = parse("ts-js", "src/app.tsx");
    assert_has_node(&res, "UserService");
    assert_has_node(&res, "Repo");
    assert_has_edge(&res, "IMPORTS");
    assert_has_edge(&res, "DEFINES");
    // Ф55: className из фикстуры → BINDS_CLASS
    assert_has_edge(&res, "BINDS_CLASS");
}

/// Ф55: React className="..." → BINDS_CLASS (INFERRED, дедуп по имени на файл);
/// динамические значения (шаблоны, clsx) статикой не резолвим — граница.
#[test]
fn test_tsx_classname_binds_class() {
    let ex = AstCodeExtractor::new();
    let mut res = AstScanResult::default();
    ex.parse_file(
        "src/App.tsx",
        r#"export const a = () => <div className="card wide">x</div>;
export const b = () => <button className="card">y</button>;
export const c = () => <div className={`card ${x}`}>z</div>;
export const d = () => <div className={clsx("card", cond)}>w</div>;
"#,
        &mut res,
    );
    let binds: Vec<&str> = res
        .edges
        .iter()
        .filter(|e| e.label == "BINDS_CLASS")
        .map(|e| e.target_node_id.as_str())
        .collect();
    assert!(binds.contains(&"cssclass:card"), "{:?}", binds);
    assert!(binds.contains(&"cssclass:wide"), "{:?}", binds);
    // дедуп: card в двух статических литералах → одно ребро на имя
    assert_eq!(
        binds.iter().filter(|t| **t == "cssclass:card").count(),
        1,
        "{:?}",
        binds
    );
    // шаблонная интерполяция и clsx — вне скоупа
    assert_eq!(binds.len(), 2, "{:?}", binds);
}

#[test]
fn test_spec_go() {
    let res = parse("go", "store/row.go");
    assert_has_node(&res, "Row");
    assert_has_node(&res, "Get");
    assert_has_edge(&res, "DEFINES");
}

#[test]
fn test_spec_sql() {
    let res = parse("sql", "migrations/init.sql");
    assert_has_node(&res, "users");
    assert_has_node(&res, "orders");
    assert_has_edge(&res, "FOREIGN_KEY_TO");
}

#[test]
fn test_spec_php() {
    let res = parse("php", "app/Models/UserRepository.php");
    assert_has_node(&res, "UserRepository");
    assert_has_node(&res, "Timestamps");
    assert_has_edge(&res, "IMPORTS");
    assert_has_edge(&res, "INHERITS");
    assert_has_edge(&res, "IMPLEMENTS");
}

#[test]
fn test_spec_dart() {
    let res = parse("dart", "lib/services/user.dart");
    assert_has_node(&res, "UserService");
    assert_has_node(&res, "Mix");
    assert_has_edge(&res, "IMPORTS");
    assert_has_edge(&res, "INHERITS");
    assert_has_edge(&res, "IMPLEMENTS");
}

#[test]
fn test_spec_java() {
    let res = parse("java", "src/main/java/UserService.java");
    assert_has_node(&res, "UserService");
    assert_has_node(&res, "Repo");
    assert_has_edge(&res, "IMPORTS");
    assert_has_edge(&res, "IMPLEMENTS");
}

#[test]
fn test_spec_csharp() {
    let res = parse("csharp", "Services/UserService.cs");
    assert_has_node(&res, "UserService");
    assert_has_edge(&res, "IMPORTS");
    assert_has_edge(&res, "INHERITS");
}

#[test]
fn test_spec_c_cpp() {
    let res = parse("c-cpp", "src/row.c");
    assert_has_node(&res, "Row");
    assert_has_node(&res, "get");
    assert_has_edge(&res, "IMPORTS");
    assert_has_edge(&res, "DEFINES");
}

#[test]
fn test_spec_kotlin() {
    let res = parse("kotlin", "src/UserService.kt");
    assert_has_node(&res, "UserService");
    assert_has_edge(&res, "IMPORTS");
    assert_has_edge(&res, "INHERITS");
}

#[test]
fn test_spec_swift() {
    let res = parse("swift", "Sources/App/UserService.swift");
    assert_has_node(&res, "UserService");
    assert_has_node(&res, "Repo");
    assert_has_edge(&res, "IMPORTS");
    assert_has_edge(&res, "INHERITS");
}

#[test]
fn test_spec_ruby() {
    let res = parse("ruby", "app/models/row.rb");
    assert_has_node(&res, "Row");
    assert_has_node(&res, "get");
    assert_has_edge(&res, "IMPORTS");
    assert_has_edge(&res, "INHERITS");
}

#[test]
fn test_spec_sfc() {
    let res = parse("sfc", "src/components/Card.vue");
    // script → импорты; template → BINDS_CLASS и компоненты; style → CssClass
    assert_has_edge(&res, "IMPORTS");
    assert_has_edge(&res, "BINDS_CLASS");
    assert_has_edge(&res, "DEFINES");
    // класс .card определён и в <style>, и связан в <template> — узел один
    let class_nodes: Vec<_> = res
        .nodes
        .iter()
        .filter(|n| n.node_type == "CssClass" && n.label == "card")
        .collect();
    assert_eq!(class_nodes.len(), 1, "класс .card должен быть одним узлом");
}

#[test]
fn test_spec_html() {
    let res = parse("html", "public/index.html");
    // Element по id
    assert_has_node(&res, "div#header");
    assert_has_node(&res, "input#login");
    let el = res.nodes.iter().find(|n| n.label == "div#header").unwrap();
    assert_eq!(el.node_type, "Element");
    assert_eq!(el.file_path, "public/index.html");
    // стили/скрипты/классы/маршруты
    assert_has_edge(&res, "STYLES");
    assert_has_edge(&res, "IMPORTS");
    assert_has_edge(&res, "BINDS_CLASS");
    assert_has_edge(&res, "ROUTE");
}

#[test]
fn test_spec_html_routes() {
    let res = parse("html", "public/index.html");
    let route_targets: Vec<&str> = res
        .edges
        .iter()
        .filter(|e| e.label == "ROUTE")
        .map(|e| e.target_node_id.as_str())
        .collect();
    assert!(
        route_targets.contains(&"route:GET /users"),
        "href → GET: {:?}",
        route_targets
    );
    assert!(
        route_targets.contains(&"route:POST /api/login"),
        "form method=post"
    );
    assert!(route_targets.contains(&"route:POST /api/save"), "hx-post");
    // внешний URL и якоря не дают маршрутов (в фикстуре их нет — проверяем
    // отсутствие мусорных route:-целей без ведущего "/")
    for t in &route_targets {
        let Some(path) = t.split_once(' ').map(|(_, p)| p) else {
            panic!("маршрут без метода: {t}");
        };
        assert!(path.starts_with('/'), "маршрут без in-app пути: {t}");
    }
}

#[test]
fn test_spec_blade() {
    let res = parse("blade", "resources/views/home.blade.php");
    // blade идёт HTML-парсером (Ф48.1), а не PHP-экстрактором
    assert_has_node(&res, "div#page");
    assert_has_edge(&res, "BINDS_CLASS");
    assert_has_edge(&res, "ROUTE");
    assert_eq!(
        LangSpec::for_path("resources/views/home.blade.php")
            .unwrap()
            .name,
        "blade"
    );
    // при этом обычный .php — по-прежнему PHP
    assert_eq!(
        LangSpec::for_path("app/Models/User.php").unwrap().name,
        "php"
    );
}

/// P0-6 (T-79.1): HTML/Blade с кириллицей и HTML-комментариями не паникует
/// (byte index is not a char boundary) и сохраняет точный номер строки.
#[test]
fn test_html_cyrillic_with_comments_no_panic() {
    let html = "<p>Привет</p>\n<!-- кириллический\nкомментарий -->\n<div id=\"элемент\" class=\"карточка\">тест</div>\n";
    let ex = AstCodeExtractor::new();
    let mut res = ob2h::project::AstScanResult::default();
    ex.parse_file("views/index.html", html, &mut res);

    let el = res
        .nodes
        .iter()
        .find(|n| n.node_id == "el:views/index.html#элемент")
        .expect("ожидается узел el:views/index.html#элемент");
    assert_eq!(el.node_type, "Element");
    assert_eq!(el.line_start, 4, "переводы строк внутри комментария сохраняются");

    // То же самое на одной строке, где сдвиг офсета гарантированно бил внутрь 2-байтного UTF-8
    let oneline = "<p>Привет</p><!-- кириллический комментарий --><div id=\"элемент\">тест</div>";
    let mut res2 = ob2h::project::AstScanResult::default();
    ex.parse_file("views/inline.blade.php", oneline, &mut res2);
    assert!(
        res2.nodes
            .iter()
            .any(|n| n.node_id == "el:views/inline.blade.php#элемент"),
        "ожидается узел el:views/inline.blade.php#элемент в blade-шаблоне"
    );
}

#[test]
fn test_spec_css() {
    let res = parse("css", "assets/app.css");
    assert_has_node(&res, "card");
    assert_has_node(&res, "sidebar");
    assert_has_node(&res, "main-color");
    let cls = res.nodes.iter().find(|n| n.label == "card").unwrap();
    assert_eq!(cls.node_type, "CssClass");
    let var = res.nodes.iter().find(|n| n.label == "main-color").unwrap();
    assert_eq!(var.node_type, "CssVar");
    assert_has_edge(&res, "IMPORTS");
    assert_has_edge(&res, "DEFINES");
    // 48.5: дедуп — .card встречается в фикстуре дважды (корень и @media) →
    // один узел; номер строки — первого вхождения
    let card_count = res
        .nodes
        .iter()
        .filter(|n| n.node_type == "CssClass" && n.label == "card")
        .count();
    assert_eq!(card_count, 1);
}

/// 48.5: 200 правил с `.card` → один узел `cssclass:card`.
#[test]
fn test_css_class_dedup_many_rules() {
    let mut css = String::new();
    for i in 0..200 {
        css.push_str(&format!(".rule{} {{ color: red; }}\n", i));
        css.push_str(".card { margin: 0; }\n");
    }
    let ex = AstCodeExtractor::new();
    let mut res = AstScanResult::default();
    ex.parse_file("assets/big.css", &css, &mut res);
    let card_count = res
        .nodes
        .iter()
        .filter(|n| n.node_type == "CssClass" && n.label == "card")
        .count();
    assert_eq!(card_count, 1, "200 повторов .card должны дать один узел");
    assert_eq!(
        res.nodes
            .iter()
            .filter(|n| n.node_type == "CssClass")
            .count(),
        201
    );
}

/// Цели рёбер Ф48: file:/css: узлы типизируются таблицей префиксов (ADR-AST-6).
#[test]
fn test_node_type_for_prefix_48() {
    let (t, label) = ob2h::project::ast::node_type_for_prefix("file:assets/app.css").unwrap();
    assert_eq!(t, "File");
    assert_eq!(label, "assets/app.css");
    let (t, label) = ob2h::project::ast::node_type_for_prefix("css:assets/tailwind").unwrap();
    assert_eq!(t, "Stylesheet");
    assert_eq!(label, "assets/tailwind");
    let (t, label) = ob2h::project::ast::node_type_for_prefix("cssclass:card").unwrap();
    assert_eq!(t, "CssClass");
    assert_eq!(label, "card");
}

#[test]
fn test_spec_jupyter() {
    let res = parse("jupyter", "notebooks/analysis.ipynb");
    // Notebook-узел + символы из code-ячеек; markdown-ячейка игнорируется
    assert_has_node(&res, "analysis.ipynb");
    assert_has_node(&res, "load");
    assert_has_node(&res, "Repo");
    assert_has_node(&res, "get");
    let nb = res
        .nodes
        .iter()
        .find(|n| n.node_type == "Notebook")
        .expect("нет Notebook-узла");
    assert!(nb.description.contains("code-ячеек: 2"));
    assert_has_edge(&res, "IMPORTS");
    assert_has_edge(&res, "DEFINES");
    assert_has_edge(&res, "INHERITS");
    // 52.1: outputs не читаются — заглушка base64 не породила узлов
    assert!(
        !res.nodes.iter().any(|n| n.label.contains("base64")),
        "outputs не должны парситься"
    );
    // номера строк — по склеенному коду ячеек (offset сквозной)
    let load = res.nodes.iter().find(|n| n.label == "load").unwrap();
    assert_eq!(load.line_start, 2, "первая строка первой code-ячейки");
    let get = res.nodes.iter().find(|n| n.label == "get").unwrap();
    assert!(get.line_start > load.line_start, "offset второй ячейки больше");
}

/// «ipynb без cells» — только File-узел (52.1), без паники.
#[test]
fn test_notebook_without_cells() {
    let ex = AstCodeExtractor::new();
    let mut res = AstScanResult::default();
    ex.parse_file(
        "broken.ipynb",
        r#"{"metadata": {}, "nbformat": 4}"#,
        &mut res,
    );
    assert!(res.nodes.iter().all(|n| n.node_type == "File"));
}

#[test]
fn test_spec_solidity() {
    let res = parse("solidity", "contracts/Token.sol");
    assert_has_node(&res, "Token");
    assert_has_node(&res, "transfer");
    assert_has_node(&res, "balances");
    let mapping = res
        .nodes
        .iter()
        .find(|n| n.node_type == "Mapping")
        .expect("нет Mapping-узла");
    assert_eq!(mapping.label, "balances");
    assert_has_edge(&res, "IMPORTS");
    assert_has_edge(&res, "DEFINES");
    // `is IToken, Ownable`: первая база INHERITS, вторая IMPLEMENTS
    let inherits: Vec<_> = res
        .edges
        .iter()
        .filter(|e| e.label == "INHERITS")
        .map(|e| e.target_node_id.clone())
        .collect();
    assert!(inherits.contains(&"class:IToken".to_string()), "{:?}", inherits);
    let implements: Vec<_> = res
        .edges
        .iter()
        .filter(|e| e.label == "IMPLEMENTS")
        .map(|e| e.target_node_id.clone())
        .collect();
    assert!(implements.contains(&"interface:Ownable".to_string()), "{:?}", implements);
    assert_has_edge(&res, "USES_SCHEMA");
    // event/constructor тоже Function-узлы
    assert_has_node(&res, "Transfer");
    assert!(res
        .nodes
        .iter()
        .any(|n| n.label == "constructor" && n.node_type == "Function"));
}

#[test]
fn test_spec_zig() {
    let res = parse("zig", "src/main.zig");
    assert_has_node(&res, "main");
    assert_has_node(&res, "compute");
    assert_has_node(&res, "Point");
    let point = res.nodes.iter().find(|n| n.label == "Point").unwrap();
    assert_eq!(point.node_type, "Struct");
    // pub const (не структура) → Variable
    let version = res.nodes.iter().find(|n| n.label == "version").unwrap();
    assert_eq!(version.node_type, "Variable");
    // @import("std") → pkg:zig:std, @import("mod.zig") → file:
    let imports: Vec<_> = res
        .edges
        .iter()
        .filter(|e| e.label == "IMPORTS")
        .map(|e| e.target_node_id.clone())
        .collect();
    assert!(imports.contains(&"pkg:zig:std".to_string()), "{:?}", imports);
    assert!(imports.contains(&"file:mod.zig".to_string()), "{:?}", imports);
    // тест → Function с label test_* (совместимо с entrypoint_reason)
    let test = res
        .nodes
        .iter()
        .find(|n| n.label == "test_compute doubles")
        .expect("zig-тест не найден");
    assert_eq!(test.node_type, "Function");
    assert_has_edge(&res, "DEFINES");
}

// --- Ф49: API-контракты (proto / graphql / openapi) и мосты ---

#[test]
fn test_spec_proto() {
    let res = parse("proto", "proto/demo.proto");
    assert_has_node(&res, "demo.v1");
    assert_has_node(&res, "UserService");
    assert_has_node(&res, "GetUser");
    assert_has_node(&res, "User");
    assert_has_node(&res, "Status");
    let svc = res.nodes.iter().find(|n| n.node_type == "Service").unwrap();
    assert!(svc.node_id.starts_with("service:"));
    // rpc внутри сервиса: service →(DEFINES)→ rpc
    assert!(res.edges.iter().any(|e| e.label == "DEFINES"
        && e.source_node_id.ends_with("service:proto/demo.proto:UserService")
        && e.target_node_id.ends_with("fn:proto/demo.proto:GetUser")));
    assert_has_edge(&res, "IMPORTS");
    assert_has_edge(&res, "USES_SCHEMA");
}

#[test]
fn test_spec_graphql() {
    let res = parse("graphql", "schema/schema.graphql");
    assert_has_node(&res, "User");
    assert_has_node(&res, "Node");
    assert_has_node(&res, "Role");
    // поля Query/Mutation → Function-узлы
    assert_has_node(&res, "users");
    assert_has_node(&res, "createUser");
    let users = res.nodes.iter().find(|n| n.label == "users").unwrap();
    assert_eq!(users.node_type, "Function");
    assert!(users.description.contains("Query"));
    let cu = res.nodes.iter().find(|n| n.label == "createUser").unwrap();
    assert!(cu.description.contains("Mutation"));
    assert_has_edge(&res, "DEFINES");
}

/// 49.5: openapi.json и openapi.yaml дают одинаковый семантический результат.
#[test]
fn test_openapi_json_yaml_parity() {
    let ex = AstCodeExtractor::new();
    let mut jres = AstScanResult::default();
    ex.parse_file("openapi.json", spec("openapi").fixture, &mut jres);

    let yaml = r##"openapi: 3.0.0
info:
  title: Demo API
  version: 1.0.0
paths:
  /api/users:
    get:
      summary: Список пользователей
      parameters:
        - name: limit
          in: query
          schema:
            type: integer
    post:
      requestBody:
        $ref: "#/components/schemas/NewUser"
components:
  schemas:
    NewUser:
      type: object
      properties:
        profile:
          $ref: "#/components/schemas/Profile"
    Profile:
      type: object
"##;
    let mut yres = AstScanResult::default();
    ex.parse_file("openapi.yaml", yaml, &mut yres);

    // node_id содержит имя файла — нормализуем для сравнения семантики
    let norm = |s: &str| s.replace("openapi.json", "OPENAPI").replace("openapi.yaml", "OPENAPI");
    let sig = |r: &AstScanResult| {
        let mut nodes: Vec<(String, String, String)> = r
            .nodes
            .iter()
            .filter(|n| n.node_type != "File")
            .map(|n| (norm(&n.node_id), n.node_type.clone(), n.label.clone()))
            .collect();
        nodes.sort();
        let mut edges: Vec<(String, String, String)> = r
            .edges
            .iter()
            .map(|e| {
                (
                    norm(&e.source_node_id),
                    norm(&e.target_node_id),
                    e.label.clone(),
                )
            })
            .collect();
        edges.sort();
        (nodes, edges)
    };
    assert_eq!(sig(&jres), sig(&yres), "json и yaml должны быть эквивалентны");

    // ключевые узлы: endpoint + парный route: (тот же id, что у серверных роутов)
    assert!(jres.nodes.iter().any(|n| n.node_id == "route:GET /api/users"));
    assert!(jres
        .nodes
        .iter()
        .any(|n| n.node_type == "Endpoint" && n.label == "GET /api/users"));
    assert!(jres.nodes.iter().any(|n| n.node_type == "Struct" && n.label == "NewUser"));
    // route: →(SERVES_ENDPOINT)→ endpoint
    assert!(jres.edges.iter().any(|e| e.label == "SERVES_ENDPOINT"
        && e.source_node_id == "route:GET /api/users"));
    // requestBody $ref → USES_SCHEMA к schema-узлу
    assert!(jres.edges.iter().any(|e| e.label == "USES_SCHEMA"
        && e.target_node_id == "struct:openapi.json:NewUser"));
    // parameters → Field
    assert!(jres.nodes.iter().any(|n| n.node_type == "Field" && n.label == "limit"));
}

/// 49.4: мосты — fetch('/api/users') → SERVES_ENDPOINT к route:-узлу;
/// похожий, но другой путь связи не даёт (негативный тест на шум).
#[test]
fn test_http_bridges() {
    let ex = AstCodeExtractor::new();
    let mut res = AstScanResult::default();
    // контракт
    ex.parse_file("openapi.json", spec("openapi").fixture, &mut res);
    // клиент с точным и неточным путём
    ex.parse_file(
        "src/client.ts",
        r#"import { api } from './api';

export function load() {
    return fetch("/api/users");
}

export function loadWrong() {
    return axios.get("/api/user");
}
"#,
        &mut res,
    );
    ob2h::project::ast::resolve_bridges(&mut res);

    let serves: Vec<_> = res
        .edges
        .iter()
        .filter(|e| e.label == "SERVES_ENDPOINT" && e.source_node_id == "file:src/client.ts")
        .map(|e| e.target_node_id.clone())
        .collect();
    assert!(
        serves.contains(&"route:GET /api/users".to_string()),
        "точное совпадение даёт мост: {:?}",
        serves
    );
    assert!(
        !serves.iter().any(|t| t.contains("/api/user ")),
        "похожий путь /api/user не должен матчиться: {:?}",
        serves
    );
}

/// 49.4г: proto rpc ↔ хендлер по нормализованному имени (camelCase↔snake_case).
#[test]
fn test_rpc_bridge() {
    let ex = AstCodeExtractor::new();
    let mut res = AstScanResult::default();
    ex.parse_file("proto/demo.proto", spec("proto").fixture, &mut res);
    ex.parse_file(
        "src/handler.rs",
        r#"pub fn get_user(id: u64) -> Option<User> {
    None
}
"#,
        &mut res,
    );
    ob2h::project::ast::resolve_bridges(&mut res);
    assert!(res.edges.iter().any(|e| e.label == "PROVIDES_RPC"
        && e.source_node_id == "fn:src/handler.rs:get_user"
        && e.target_node_id == "fn:proto/demo.proto:GetUser"));
}

// --- Ф50: IaC (Terraform / Dockerfile / compose / k8s) ---

#[test]
fn test_spec_terraform() {
    let mut res = parse("terraform", "infra/main.tf");
    ob2h::project::ast::resolve_bridges(&mut res);
    assert_has_node(&res, "yandex_compute_instance.app");
    let r = res
        .nodes
        .iter()
        .find(|n| n.label == "yandex_compute_instance.app")
        .unwrap();
    assert_eq!(r.node_type, "Resource");
    assert!(r.description.contains("провайдер: yandex"));
    assert_has_node(&res, "network");
    assert_has_node(&res, "region");
    assert_has_node(&res, "endpoint");
    // module source ./modules/vpc → file:
    assert!(res.edges.iter().any(|e| e.label == "DEPENDS_ON"
        && e.source_node_id.ends_with("module:infra/main.tf:network")
        && e.target_node_id == "file:modules/vpc"));
    // depends_on → ресурс из этого же скана (PendingRef резолв)
    assert!(res.edges.iter().any(|e| e.label == "DEPENDS_ON"
        && e.target_node_id.ends_with("resource:infra/main.tf:yandex_compute_instance.app")));
}

#[test]
fn test_spec_dockerfile() {
    let res = parse("dockerfile", "Dockerfile");
    // два FROM (multi-stage) → два BaseImage, без узлов стейджей
    let images: Vec<_> = res
        .nodes
        .iter()
        .filter(|n| n.node_type == "BaseImage")
        .map(|n| n.label.as_str())
        .collect();
    assert!(images.contains(&"node:20-alpine"), "{:?}", images);
    assert!(images.contains(&"nginx:1.27"), "{:?}", images);
    assert_eq!(images.len(), 2);
    // ARG/ENV → EnvVar
    let envs: Vec<_> = res
        .nodes
        .iter()
        .filter(|n| n.node_type == "EnvVar")
        .map(|n| n.label.as_str())
        .collect();
    assert!(envs.contains(&"NODE_ENV"), "{:?}", envs);
    assert!(envs.contains(&"APP_HOME"), "{:?}", envs);
    // COPY локальных путей → DEPENDS_ON к file:
    assert!(res.edges.iter().any(|e| e.label == "DEPENDS_ON"
        && e.target_node_id == "file:package.json"));
    // WORKDIR/EXPOSE/CMD — в description файла
    let file = res.nodes.iter().find(|n| n.node_type == "File").unwrap();
    assert!(file.description.contains("EXPOSE 3000"));
    assert!(file.description.contains("CMD"));
}

#[test]
fn test_spec_compose() {
    let res = parse("compose", "compose.yaml");
    assert_has_node(&res, "api");
    assert_has_node(&res, "db");
    let api = res.nodes.iter().find(|n| n.label == "api").unwrap();
    assert_eq!(api.node_type, "Service");
    // image → BaseImage
    assert!(res
        .nodes
        .iter()
        .any(|n| n.node_type == "BaseImage" && n.label == "postgres:16"));
    // build → file:api/Dockerfile
    assert!(res.edges.iter().any(|e| e.label == "DEPENDS_ON"
        && e.source_node_id.ends_with("svc:compose.yaml:api")
        && e.target_node_id == "file:api/Dockerfile"));
    // depends_on api → db
    assert!(res.edges.iter().any(|e| e.label == "DEPENDS_ON"
        && e.source_node_id.ends_with("svc:compose.yaml:api")
        && e.target_node_id.ends_with("svc:compose.yaml:db")));
    // ports → Port, volumes/networks → MOUNTS
    assert!(res.nodes.iter().any(|n| n.node_type == "Port" && n.label.contains("8080")));
    assert!(res.edges.iter().any(|e| e.label == "MOUNTS"
        && e.source_node_id.ends_with("svc:compose.yaml:api")));
    // environment → EnvVar
    assert!(res.nodes.iter().any(|n| n.node_type == "EnvVar" && n.label == "RUST_LOG"));
}

#[test]
fn test_spec_k8s() {
    let mut res = parse("k8s", "k8s/app.yaml");
    ob2h::project::ast::resolve_bridges(&mut res);
    assert_has_node(&res, "Deployment/api");
    assert_has_node(&res, "ConfigMap/api-config");
    let dep = res
        .nodes
        .iter()
        .find(|n| n.label == "Deployment/api")
        .unwrap();
    assert_eq!(dep.node_type, "K8sResource");
    // image → BaseImage
    assert!(res
        .nodes
        .iter()
        .any(|n| n.node_type == "BaseImage" && n.label == "ghcr.io/example/api:1.4.2"));
    // configMapRef → DEPENDS_ON к ConfigMap (PendingRef резолв)
    assert!(res.edges.iter().any(|e| e.label == "DEPENDS_ON"
        && e.source_node_id.ends_with("k8s:k8s/app.yaml:Deployment/api")
        && e.target_node_id.ends_with("ConfigMap/api-config")));
    // selector ↔ labels → BINDS_SELECTOR
    assert!(res.edges.iter().any(|e| e.label == "BINDS_SELECTOR"
        && e.source_node_id.ends_with("Deployment/api")
        && e.target_node_id.ends_with("ConfigMap/api-config")));
}

/// 50.5: обычный YAML (CI-workflow, application.yaml) не порождает узлов
/// кроме File; k8s-спека матчится только по каталогу.
#[test]
fn test_yaml_classifier() {
    let ex = AstCodeExtractor::new();
    for (path, content) in [
        (
            ".github/workflows/ci.yml",
            "jobs:\n  build:\n    runs-on: ubuntu-latest\n",
        ),
        (
            "config/application.yaml",
            "server:\n  port: 8080\nspring:\n  datasource: db\n",
        ),
        (
            "k8s/notes.yaml",
            "# просто заметки\nkey: value\n",
        ),
    ] {
        let mut res = AstScanResult::default();
        ex.parse_file(path, content, &mut res);
        assert!(
            res.nodes.iter().all(|n| n.node_type == "File"),
            "{}: лишние узлы {:?}",
            path,
            res.nodes
                .iter()
                .map(|n| n.node_type.clone())
                .collect::<Vec<_>>()
        );
    }
    assert!(LangSpec::for_path("k8s/app.yaml").unwrap().name == "k8s");
    assert!(LangSpec::for_path("deploy/svc.yml").unwrap().name == "k8s");
    assert!(LangSpec::for_path("chart/values.yaml").unwrap().name == "k8s");
    // случайный корневой yaml — не k8s и не compose
    assert!(LangSpec::for_path("config/application.yaml").is_none());
    assert_eq!(LangSpec::for_path("compose.yaml").unwrap().name, "compose");
    assert_eq!(LangSpec::for_path("Dockerfile").unwrap().name, "dockerfile");
    assert_eq!(LangSpec::for_path("api/Dockerfile.web").unwrap().name, "dockerfile");
    assert_eq!(LangSpec::for_path("infra/main.tf").unwrap().name, "terraform");
}

#[test]
fn test_spec_scala() {
    let res = parse("scala", "src/main/scala/UserService.scala");
    assert_has_node(&res, "UserService");
    assert_has_node(&res, "Repo");
    assert_has_edge(&res, "IMPORTS");
    assert_has_edge(&res, "INHERITS");
    assert_has_edge(&res, "IMPLEMENTS");
}

#[test]
fn test_spec_lua() {
    let res = parse("lua", "scripts/store.lua");
    assert_has_node(&res, "get");
    assert_has_node(&res, "put");
    assert_has_edge(&res, "IMPORTS");
    assert_has_edge(&res, "DEFINES");
}

#[test]
fn test_spec_elixir() {
    let res = parse("elixir", "lib/store.ex");
    assert_has_node(&res, "Store");
    assert_has_node(&res, "Repo");
    assert_has_edge(&res, "IMPORTS");
    assert_has_edge(&res, "DEFINES");
}

#[test]
fn test_spec_shell() {
    let res = parse("shell", "scripts/deploy.sh");
    assert_has_node(&res, "get");
    assert_has_node(&res, "put");
    assert_has_edge(&res, "IMPORTS");
    assert_has_edge(&res, "DEFINES");
}

/// NODE_TYPE_BY_PREFIX (Ф47.3, ADR-AST-6): известные префиксы → тип и метка
/// без префикса; неизвестный → None (в scan_project даёт ExternalModule).
#[test]
fn test_node_type_for_prefix() {
    let (t, label) = ob2h::project::ast::node_type_for_prefix("route:GET /users").unwrap();
    assert_eq!(t, "Route");
    assert_eq!(label, "GET /users");

    let (t, label) = ob2h::project::ast::node_type_for_prefix("table:users").unwrap();
    assert_eq!(t, "Table");
    assert_eq!(label, "users");

    let (t, label) = ob2h::project::ast::node_type_for_prefix("pkg:rust:serde_json").unwrap();
    assert_eq!(t, "ExternalPackage");
    assert_eq!(label, "rust:serde_json");

    assert!(ob2h::project::ast::node_type_for_prefix("module:std").is_none());
}


// --- Ф51: манифесты пакетов и граф зависимостей ---

/// 51.5: serde_json из Cargo.toml + use serde_json из кода → ОДИН узел
/// pkg:rust:serde_json с версией из манифеста.
#[test]
fn test_manifest_import_merge() {
    let ex = AstCodeExtractor::new();
    let mut res = AstScanResult::default();
    ex.parse_file("Cargo.toml", spec("manifest-cargo").fixture, &mut res);
    ex.parse_file(
        "src/lib.rs",
        r#"use serde_json::Value;

pub fn parse(v: &str) -> Value {
    serde_json::from_str(v).unwrap()
}
"#,
        &mut res,
    );
    ob2h::project::ast::consolidate_external_imports(&mut res);

    let pkg_nodes: Vec<_> = res
        .nodes
        .iter()
        .filter(|n| n.node_id == "pkg:rust:serde_json")
        .collect();
    assert_eq!(pkg_nodes.len(), 1, "узел пакета должен быть один");
    assert!(pkg_nodes[0].description.contains("1.0"), "версия из манифеста");
    assert!(res.edges.iter().any(|e| e.label == "IMPORTS"
        && e.source_node_id == "file:src/lib.rs"
        && e.target_node_id == "pkg:rust:serde_json"));
    // path-зависимость Cargo → внутренний граф (file:)
    assert!(res.edges.iter().any(|e| e.label == "DEPENDS_ON"
        && e.source_node_id == "file:Cargo.toml"
        && e.target_node_id == "file:../local-crate/Cargo.toml"));
    // git-зависимость → ExternalModule
    assert!(res.edges.iter().any(|e| e.label == "DEPENDS_ON"
        && e.target_node_id == "module:https://github.com/x/y"));
    // dev-зависимость — вес 0.3
    assert!(res.edges.iter().any(|e| e.label == "DEPENDS_ON"
        && e.target_node_id == "pkg:rust:tempfile"
        && (e.weight - 0.3).abs() < 1e-9));
}

/// 51.5: lock-файлы не матчатся ни одной спецификацией.
#[test]
fn test_lock_files_ignored() {
    for f in [
        "Cargo.lock",
        "package-lock.json",
        "pnpm-lock.yaml",
        "poetry.lock",
        "yarn.lock",
    ] {
        assert!(LangSpec::for_path(f).is_none(), "{f} не должен парситься");
    }
}

/// 51.5: requirements.txt — unpinned/комментарии/-r не ломают разбор.
#[test]
fn test_requirements_unpinned() {
    let res = parse("manifest-requirements", "requirements.txt");
    let deps: Vec<(&str, f64)> = res
        .edges
        .iter()
        .filter(|e| e.label == "DEPENDS_ON")
        .map(|e| {
            (
                e.target_node_id.strip_prefix("pkg:pypi:").unwrap_or(""),
                e.weight,
            )
        })
        .collect();
    assert!(deps.contains(&("requests", 1.0)), "{:?}", deps);
    assert!(deps.contains(&("flask", 0.5)), "{:?}", deps);
    assert!(deps.contains(&("gunicorn", 0.5)), "{:?}", deps);
    assert!(!deps.iter().any(|(n, _)| n.contains("other")));
    assert_eq!(deps.len(), 3);
}

/// 51.5: go.mod (require-блок, indirect), npm scripts, composer, pubspec, pyproject.
#[test]
fn test_manifests_go_npm_composer() {
    let go = parse("manifest-gomod", "go.mod");
    assert!(go.edges.iter().any(|e| e.target_node_id == "pkg:go:github.com/pkg/errors"
        && (e.weight - 1.0).abs() < 1e-9));
    assert!(go.edges.iter().any(|e| e.target_node_id == "pkg:go:golang.org/x/net"
        && (e.weight - 0.3).abs() < 1e-9));

    let npm = parse("manifest-npm", "package.json");
    assert!(npm
        .nodes
        .iter()
        .any(|n| n.node_type == "Script" && n.label == "build"));
    assert!(npm.edges.iter().any(|e| e.target_node_id == "pkg:npm:react"
        && (e.weight - 0.5).abs() < 1e-9));
    assert!(npm.edges.iter().any(|e| e.target_node_id == "pkg:npm:axios"
        && (e.weight - 1.0).abs() < 1e-9));
    assert!(npm.edges.iter().any(|e| e.target_node_id == "pkg:npm:typescript"
        && (e.weight - 0.3).abs() < 1e-9));

    let composer = parse("manifest-composer", "composer.json");
    assert!(composer
        .edges
        .iter()
        .any(|e| e.target_node_id == "pkg:composer:laravel/framework"
            && (e.weight - 0.5).abs() < 1e-9));

    let pubspec = parse("manifest-pubspec", "pubspec.yaml");
    assert!(pubspec
        .edges
        .iter()
        .any(|e| e.target_node_id == "pkg:pub:http" && (e.weight - 0.5).abs() < 1e-9));

    let pyproject = parse("manifest-pyproject", "pyproject.toml");
    assert!(pyproject
        .edges
        .iter()
        .any(|e| e.target_node_id == "pkg:pypi:pydantic" && (e.weight - 1.0).abs() < 1e-9));
    assert!(pyproject
        .edges
        .iter()
        .any(|e| e.target_node_id == "pkg:pypi:fastapi" && (e.weight - 0.5).abs() < 1e-9));
    assert!(pyproject
        .edges
        .iter()
        .any(|e| e.target_node_id == "pkg:pypi:pytest" && (e.weight - 0.3).abs() < 1e-9));
}

/// Ф54: многострочные сигнатуры функций не теряются (было: построчный матч
/// rust_fn_re молча пропускал сигнатуры с переносом) — parse_ts_js и весь
/// слой Ф49–Ф52 не попадали в граф.
#[test]
fn test_multiline_fn_signature() {
    let ex = AstCodeExtractor::new();
    let mut res = AstScanResult::default();
    ex.parse_file(
        "src/lib.rs",
        r#"pub struct S {
    x: u32,
}

impl S {
    #[get("/items")]
    fn build(
        &self,
        name: &str,
    ) -> S {
        S { x: 1 }
    }
}
"#,
        &mut res,
    );
    assert_has_node(&res, "build");
    let build = res.nodes.iter().find(|n| n.label == "build").unwrap();
    assert_eq!(build.line_start, 7);
    // ROUTE-атрибут над многострочной сигнатурой всё ещё ловится
    assert_has_edge(&res, "ROUTE");
}

// ── Фаза 78 (issue #3): ассемблер — asm-gas / asm-intel ──

use ob2h::project::ast::{asm_dialect, asm_label_skipped, AsmDialect};

/// T-78.1: сниффинг диалекта — четыре мини-файла (по одному на диалект).
#[test]
fn test_asm_dialect_sniffing() {
    let gas = r#".globl my_func
.text
my_func:
    call other
    ret
"#;
    assert_eq!(asm_dialect(gas, "s"), AsmDialect::GasAtt);

    let gas_intel = r#".intel_syntax noprefix
my_func:
    mov rax, rbx
    ret
"#;
    assert_eq!(asm_dialect(gas_intel, "s"), AsmDialect::GasIntel);

    let nasm = r#"%include "io.asm"
section .text
global my_start
my_start:
    call do_work
    ret
"#;
    assert_eq!(asm_dialect(nasm, "asm"), AsmDialect::Nasm);

    let masm = r#".MODEL SMALL
.CODE
MyProc PROC
    ret
MyProc ENDP
END
"#;
    assert_eq!(asm_dialect(masm, "asm"), AsmDialect::Masm);

    // Дефолт по расширению: .s → GAS AT&T, .asm → NASM.
    assert_eq!(asm_dialect("    nop\n", "s"), AsmDialect::GasAtt);
    assert_eq!(asm_dialect("    nop\n", "asm"), AsmDialect::Nasm);
    // GAS `.data`/`.text` — не MASM (design §8: смешение NASM/MASM — не ложный MASM).
    let gas_sections = ".text\nfoo:\n  ret\n.data\nmsg:\n  .string \"x\"\n";
    assert_eq!(asm_dialect(gas_sections, "s"), AsmDialect::GasAtt);
    // комментарии не голосуют
    assert_eq!(asm_dialect("; NASM-комментарий\ncall foo\n", "s"), AsmDialect::GasAtt);
}

/// T-78.2/78.3: `.S` (верхний регистр) матчится на asm-gas; GAS-фикстура
/// даёт узлы из словаря и entry-пометку.
#[test]
fn test_asm_gas_nodes_and_uppercase_ext() {
    assert_eq!(LangSpec::for_path("kernel.S").unwrap().name, "asm-gas");
    assert_eq!(LangSpec::for_path("boot.S").unwrap().name, "asm-gas");
    assert_eq!(LangSpec::for_path("n.asm").unwrap().name, "asm-intel");

    let res = parse("asm-gas", "src/boot.S");
    assert_has_node(&res, "my_func");
    assert_has_node(&res, "CONST");
    assert_has_node(&res, "PROLOGUE");
    assert_has_edge(&res, "DEFINES");
    // entry-пометка: .globl my_func
    let f = res.nodes.iter().find(|n| n.label == "my_func").unwrap();
    assert!(f.description.contains("(entry)"), "desc={}", f.description);
    assert_eq!(f.node_type, "Function");
    // .rodata-метка — Data
    let msg = res.nodes.iter().find(|n| n.label == "msg").unwrap();
    assert_eq!(msg.node_type, "Data");
}

/// T-78.3: NASM-фикстура — global/section/%define/%macro; MASM — PROC/ENDP
/// line_end и PUBLIC-entry.
#[test]
fn test_asm_intel_nasm_and_masm() {
    let res = parse("asm-intel", "src/n.asm");
    // NASM-фикстура: my_start (code label), value (dq), LIMIT (%define), SAVE_REGS (%macro)
    assert_has_node(&res, "my_start");
    assert_has_node(&res, "value");
    assert_has_node(&res, "LIMIT");
    assert_has_node(&res, "SAVE_REGS");

    // MASM: PROC даёт line_end из парного ENDP; PUBLIC — entry-пометка.
    let ex = AstCodeExtractor::new();
    let mut m = AstScanResult::default();
    ex.parse_file(
        "src/win.asm",
        r#".MODEL SMALL
.CODE
PUBLIC my_proc
my_proc PROC
    call helper
    ret
my_proc ENDP

_DATA SEGMENT
gvar dw 0
_DATA ENDS
END
"#,
        &mut m,
    );
    let proc_node = m.nodes.iter().find(|n| n.label == "my_proc").unwrap();
    assert_eq!(proc_node.node_type, "Function");
    assert!(proc_node.description.contains("(entry)"));
    assert!(proc_node.line_end > proc_node.line_start, "line_end из ENDP");
    let gvar = m.nodes.iter().find(|n| n.label == "gvar").unwrap();
    assert_eq!(gvar.node_type, "Data");
}

/// T-78.6: шумовые метки (skip-листы) не дают узлов и call_sites.
#[test]
fn test_asm_skip_lists() {
    assert!(asm_label_skipped(".L1"));
    assert!(asm_label_skipped(".LBB0_3"));
    assert!(asm_label_skipped("@@"));
    assert!(asm_label_skipped("__x86.get_pc_thunk.bp"));
    assert!(asm_label_skipped("foo.cold"));
    assert!(asm_label_skipped("foo.plt"));
    assert!(!asm_label_skipped("my_func"));
    assert!(!asm_label_skipped("aes_encrypt"));

    let ex = AstCodeExtractor::new();
    let mut res = AstScanResult::default();
    ex.parse_file(
        "src/noisy.s",
        r#".text
real_func:
    call .Llocal
    call rax
    call *%rax
    call [rbx]
    call qword ptr [rip+other]
    call foo@PLT
    ret
.L1:
.LBB0_3:
1:
__x86.get_pc_thunk.bp:
.cold:
"#,
        &mut res,
    );
    let labels = ["L1", "LBB0_3", "__x86.get_pc_thunk.bp", "cold"];
    for l in labels {
        assert!(
            !res.nodes.iter().any(|n| n.label == l),
            "шумовая метка {l} не должна становиться узлом"
        );
    }
    // числовая метка `1:` отсекается классом символов
    assert!(!res.nodes.iter().any(|n| n.node_id.ends_with(":1")));
    // call_sites: только foo (по имени, @PLT снят) и .Llocal? нет — .L skip.
    let names: Vec<&str> = res.call_sites.iter().map(|c| c.name.as_str()).collect();
    assert!(
        names.iter().all(|n| *n == "foo"),
        "шумовые/регистровые/косвенные операнды не дают call_sites: {names:?}"
    );
}

/// T-78.5: call_sites GAS → резолв CALLS type-pass'ом (same-file).
#[test]
fn test_asm_calls_resolved_same_file() {
    let ex = AstCodeExtractor::new();
    let mut res = AstScanResult::default();
    ex.parse_file(
        "src/main.s",
        r#".text
.globl entry
entry:
    call helper
    ret

helper:
    ret
"#,
        &mut res,
    );
    let added = ob2h::project::ast::resolve_calls(&mut res);
    assert!(added >= 1, "ожидалось CALLS-ребро entry→helper");
    let edge = res
        .edges
        .iter()
        .find(|e| e.label == "CALLS" && e.provenance == "RESOLVED")
        .expect("RESOLVED CALLS");
    assert!(edge.source_node_id.ends_with(":entry"));
    assert!(edge.target_node_id.ends_with(":helper"));
}

/// T-78.9: кросс-языковая цепочка C → asm через type-pass (образец
/// test_incremental_crossfile.rs; call_sites у C появились только здесь).
#[test]
fn test_asm_crossfile_c_to_asm_calls() {
    let ex = AstCodeExtractor::new();
    let mut res = AstScanResult::default();
    // asm-файл: определения функций
    ex.parse_file(
        "src/aes.S",
        r#".text
.globl aes_encrypt
aes_encrypt:
    ret

.globl aes_decrypt
aes_decrypt:
    ret
"#,
        &mut res,
    );
    // C-файл: вызов asm-метки (extern-декларация — не Function-узел,
    // резолв по имени через by_name)
    ex.parse_file(
        "src/crypto.c",
        r#"#include "aes.h"

void encrypt_block(uint8_t* out) {
    aes_encrypt(out);
}

void decrypt_block(uint8_t* in) {
    aes_decrypt(in);
}
"#,
        &mut res,
    );
    let added = ob2h::project::ast::resolve_calls(&mut res);
    let asm_calls: Vec<_> = res
        .edges
        .iter()
        .filter(|e| {
            e.label == "CALLS"
                && (e.target_node_id.contains("aes_encrypt") || e.target_node_id.contains("aes_decrypt"))
        })
        .collect();
    assert_eq!(asm_calls.len(), 2, "обе цепочки C → asm: {added} рёбер");
    for e in asm_calls {
        assert!(
            e.source_node_id.starts_with("fn:src/crypto.c:"),
            "источник — C-функция: {}",
            e.source_node_id
        );
        assert_eq!(e.provenance, "RESOLVED");
    }
}

/// Ф80.3: Rationale-узлы (`// WHY:`, `# WHY:`, `// SAFETY:`, `// INVARIANT:`, `ADR-N`)
/// извлекаются с ребром `EXPLAINS → <ближайший следующий символ>` и в regex, и в tree-sitter.
#[test]
fn test_rationale_nodes_and_explains_edges() {
    let disp = ob2h::project::ast_backend::AstParserDispatcher::new();
    let rust_src = r#"
// WHY: retry jitter prevents thundering herd on 429
// SAFETY: pointer is aligned and valid for lifetime 'a
pub fn retry_backoff() {}

// ADR-42: deterministic tie-breaking by node_id
pub fn rank_nodes() {}
"#;
    let mut res = AstScanResult::default();
    disp.parse_source("src/retry.rs", rust_src, &mut res);

    let rats: Vec<_> = res
        .nodes
        .iter()
        .filter(|n| n.node_type == "Rationale")
        .collect();
    assert!(rats.len() >= 3, "ожидаются 3 Rationale-узла: {rats:?}");
    assert!(rats.iter().all(|r| r.node_id.starts_with("rationale:src/retry.rs:")));

    let explains: Vec<_> = res
        .edges
        .iter()
        .filter(|e| e.label == "EXPLAINS")
        .collect();
    assert_eq!(explains.len(), rats.len());
    assert!(
        explains.iter().any(|e| e.target_node_id == "fn:src/retry.rs:retry_backoff"),
        "EXPLAINS должен вести на retry_backoff: {explains:?}"
    );
    assert!(
        explains.iter().any(|e| e.target_node_id == "fn:src/retry.rs:rank_nodes"),
        "EXPLAINS ADR-42 должен вести на rank_nodes: {explains:?}"
    );
    // Rationale и EXPLAINS не входят в SYMBOL_TYPES / USAGE_EDGE_LABELS (ADR-AST-5)
    assert!(!ob2h::graph::callpath::SYMBOL_TYPES.contains(&"Rationale"));
    assert!(!ob2h::graph::callpath::USAGE_EDGE_LABELS.contains(&"EXPLAINS"));
}

/// Ф80.4: кодовые вызовы не должны резолвиться в YAML/JSON/TOML data/config узлы.
#[test]
fn test_yaml_nodes_never_receive_calls_edges() {
    let ex = AstCodeExtractor::new();
    let mut res = AstScanResult::default();
    // OpenAPI YAML создаёт узел Struct с именем `User`
    ex.parse_file(
        "openapi.yaml",
        r#"openapi: "3.0.3"
paths: {}
components:
  schemas:
    User:
      type: object
      properties:
        id:
          type: string
"#,
        &mut res,
    );
    // Python код, вызывающий `User()` — не должен привязаться к openapi.yaml!
    ex.parse_file(
        "app/main.py",
        "def run():\n    return User()\n",
        &mut res,
    );
    ob2h::project::ast::resolve_calls(&mut res);
    let bad: Vec<_> = res
        .edges
        .iter()
        .filter(|e| e.label == "CALLS" && e.target_node_id.contains("openapi.yaml"))
        .collect();
    assert!(bad.is_empty(), "CALLS не должен вести в YAML-файл: {bad:?}");
}

/// Ф80.4: Python lexical shadowing — параметры def/lambda и вложенные def не
/// порождают ложных CALLS к одноимённой внешней функции корпуса.
#[cfg(feature = "treesitter")]
#[test]
fn test_python_lexical_shadowing_blocks_false_calls() {
    let disp = ob2h::project::ast_backend::AstParserDispatcher::new();
    let mut res = AstScanResult::default();
    disp.parse_source("pkg/ext.py", "def helper():\n    return 42\n", &mut res);
    disp.parse_source(
        "pkg/caller.py",
        r#"from pkg.ext import helper

def uses_param(helper):
    return helper()

def uses_lambda():
    fn = lambda helper: helper()
    return fn

def uses_nested():
    def helper():
        return 1
    return helper()

def uses_real():
    return helper()
"#,
        &mut res,
    );
    ob2h::project::ast::resolve_calls(&mut res);

    let ext_calls: Vec<_> = res
        .edges
        .iter()
        .filter(|e| e.label == "CALLS" && e.target_node_id == "fn:pkg/ext.py:helper")
        .map(|e| e.source_node_id.as_str())
        .collect();
    assert!(
        ext_calls.contains(&"fn:pkg/caller.py:uses_real"),
        "реальный вызов helper() должен резолвиться: {ext_calls:?}"
    );
    assert!(
        !ext_calls.contains(&"fn:pkg/caller.py:uses_param"),
        "параметр def helper не должен давать CALLS в ext.py: {ext_calls:?}"
    );
    assert!(
        !ext_calls.contains(&"fn:pkg/caller.py:uses_lambda"),
        "параметр lambda helper не должен давать CALLS в ext.py: {ext_calls:?}"
    );
    assert!(
        !ext_calls.contains(&"fn:pkg/caller.py:uses_nested"),
        "вложенный def helper не должен давать CALLS в ext.py: {ext_calls:?}"
    );
}

/// Ф80.4: единый file size cap (effective_max_file_bytes) распространяется и на NO_CAP-языки.
#[test]
fn test_uniform_ast_file_size_cap() {
    use ob2h::project::ast::{effective_max_file_bytes, DEFAULT_CAP_BYTES, NO_CAP};
    // Если env не переопределён — NO_CAP сводится к DEFAULT_CAP_BYTES (2 МБ)
    if std::env::var("OB2H_AST_MAX_FILE_BYTES").is_err() {
        assert_eq!(effective_max_file_bytes(NO_CAP), DEFAULT_CAP_BYTES);
        assert_eq!(effective_max_file_bytes(5 * 1024 * 1024), 5 * 1024 * 1024);
    }
}
