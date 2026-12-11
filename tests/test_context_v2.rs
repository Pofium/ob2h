//! Ф22: поведение нового build_context — гибридный пул, бюджет символов,
//! touch только вошедших записей, fallback без запроса. Без сети: эмбеддер
//! с фиксированными векторами по словарю.

use std::collections::HashMap;
use std::sync::Arc;

use async_trait::async_trait;

use ob2h::db::Database;
use ob2h::embedding::EmbeddingProvider;
use ob2h::memory::{ContextOptions, MemoryService};

/// Эмбеддер-словарь: точный текст → вектор; неизвестный текст → нулевой вектор.
struct FixedEmbedder {
    map: HashMap<String, Vec<f32>>,
    dim: usize,
}

impl FixedEmbedder {
    fn new(dim: usize) -> Self {
        Self { map: HashMap::new(), dim }
    }
    fn put(&mut self, text: &str, vec: Vec<f32>) {
        self.map.insert(text.to_string(), vec);
    }
}

#[async_trait]
impl EmbeddingProvider for FixedEmbedder {
    async fn embed(&self, texts: &[String]) -> anyhow::Result<Vec<Vec<f32>>> {
        Ok(texts
            .iter()
            .map(|t| self.map.get(t).cloned().unwrap_or_else(|| vec![0.0; self.dim]))
            .collect())
    }
    fn dim(&self) -> usize {
        self.dim
    }
}

fn long_rule(head: &str) -> String {
    format!("{head}{}", "х".repeat(180))
}

async fn setup() -> (MemoryService, Vec<String>) {
    let db = Database::in_memory().expect("db");
    let mut emb = FixedEmbedder::new(2);
    // Векторы записей различны (Ф31.1: cos ≥ 0.98 = identity-дубль → слияние при save),
    // но все в положительной полуплоскости запроса «кофе», чтобы попасть в пул.
    let coffee_a = [1.0f32, 0.0];
    let coffee_b = [0.9f32, 0.435889]; // cos(a, b) ≈ 0.9 — не дубль
    let other = [0.0f32, 1.0];
    let opposite = [-1.0f32, 0.0];
    let query = [1.0f32, 0.0];

    let a = long_rule("Кофе правило номер один");
    let b = long_rule("Кофе правило номер два");
    let c = "Независимая запись про VPS и бэкапы".to_string();
    let d = "Сторонний факт без пересечений по теме".to_string();

    emb.put(&a, coffee_a.to_vec());
    emb.put(&b, coffee_b.to_vec());
    emb.put(&c, other.to_vec());
    emb.put(&d, opposite.to_vec());
    emb.put("кофе", query.to_vec());

    let embedder = Arc::new(emb);
    let service = MemoryService::new(db, embedder);
    let ka = service.save(&a, Some("hmem-a"), "rules", 0.8, "chat", None).await.unwrap();
    let kb = service.save(&b, Some("hmem-b"), "rules", 0.7, "chat", None).await.unwrap();
    let kc = service.save(&c, Some("hmem-c"), "infra", 0.6, "chat", None).await.unwrap();
    let _kd = service.save(&d, Some("hmem-d"), "misc", 0.9, "chat", None).await.unwrap();
    (service, vec![ka, kb, kc])
}

#[tokio::test]
async fn budget_cuts_by_record_boundaries_with_marker() {
    let (service, _) = setup().await;
    // 400: первая длинная (~214) + короткая (~47) + маркер (~25) + шапка/хвост (30) ≈ 316;
    // вторая длинная запись уже не помещается.
    let opts = ContextOptions { max_chars: Some(400), ..Default::default() };
    let block = service
        .build_context(30, Some("кофе"), &opts)
        .await
        .expect("build_context");

    assert!(block.contains("<agent_memory>"));
    assert!(block.contains("</agent_memory>"));
    // Бюджет не превышен (обрезка в Rust, spill в Hermes не уходит)
    assert!(
        block.chars().count() <= 400,
        "блок {} символов > бюджета 400",
        block.chars().count()
    );
    // Первая запись помещена целиком (record-границы), вторая длинная — нет
    assert!(block.contains("Кофе правило номер один"));
    assert!(!block.contains("Кофе правило номер два"));
    assert!(block.contains("truncated"), "маркер обрезки присутствует");
}

#[tokio::test]
async fn touch_counts_only_included_records() {
    let (service, keys) = setup().await;
    // Без бюджета в блок входит весь пул (A, B, C); D не в пуле (косинус < 0, нет FTS).
    let opts = ContextOptions::default();
    service.build_context(30, Some("кофе"), &opts).await.expect("build_context");

    for key in &keys {
        let rec = service.get(key).expect("get").expect("record");
        assert_eq!(rec.access_count, 1, "запись {key} из блока должна быть touch'нута");
    }
    let d = service.get("hmem-d").expect("get").expect("record");
    assert_eq!(d.access_count, 0, "запись вне пула не трогается");
}

#[tokio::test]
async fn trust_boost_lifts_record_in_prefetch_scoring() {
    let (service, _) = setup().await;
    // B менее релевантна запросу «кофе», чем A (cos 0.9 против 1.0), но trust-петля
    // (4× helpful → trust 1.0) должна поднять её на первое место (§22.2: 0.2*trust).
    for _ in 0..4 {
        service.record_feedback("hmem-b", "helpful", None).expect("feedback");
    }
    let a_id = service.get("hmem-a").expect("get").expect("record").id;
    let b_id = service.get("hmem-b").expect("get").expect("record").id;
    let tm = service.trust_map(&[a_id, b_id]).expect("trust_map");
    assert!(tm[&b_id] > tm[&a_id], "trust B должен стать выше A");

    // Бюджет вмещает только первую запись блока — первая позиция и есть проверка.
    // Вес 0.2 — формула §22.2 (дефолт 0 выключает слагаемое, см. тест ниже).
    let opts = ContextOptions { max_chars: Some(260), trust_weight: 0.2, ..Default::default() };
    let block = service
        .build_context(30, Some("кофе"), &opts)
        .await
        .expect("build_context");
    assert!(
        block.contains("Кофе правило номер два"),
        "высокий trust должен поднять B на первое место: {block}"
    );
    assert!(!block.contains("Кофе правило номер один"));
}

#[tokio::test]
async fn default_trust_weight_keeps_relevance_order() {
    let (service, _) = setup().await;
    // Дефолт (trust_weight=0, аудит v1.3): trust-петля НЕ влияет на prefetch —
    // более релевантная A остаётся первой, несмотря на прокачанный trust B.
    for _ in 0..4 {
        service.record_feedback("hmem-b", "helpful", None).expect("feedback");
    }
    let opts = ContextOptions { max_chars: Some(260), ..Default::default() };
    let block = service
        .build_context(30, Some("кофе"), &opts)
        .await
        .expect("build_context");
    assert!(
        block.contains("Кофе правило номер один"),
        "дефолт должен сохранять порядок по релевантности: {block}"
    );
    assert!(!block.contains("Кофе правило номер два"));
}

#[tokio::test]
async fn empty_query_uses_importance_fallback() {
    let (service, _) = setup().await;
    let block = service
        .build_context(10, None, &ContextOptions::default())
        .await
        .expect("build_context");
    // Fallback: топ по importance — hmem-d (0.9) должен быть в блоке
    assert!(block.contains("Сторонний факт"));
    assert!(block.contains("<agent_memory>"));
}

#[tokio::test]
async fn fallback_output_is_deterministic() {
    let (service, _) = setup().await;
    // Fallback-путь (пустой запрос) не трогает access-счётчики → повтор вызова
    // обязан давать байт-в-байт тот же блок. Гибридный путь намеренно
    // недетерминирован между вызовами: touch усиливает реально используемые записи.
    let opts = ContextOptions { max_chars: Some(300), ..Default::default() };
    let first = service.build_context(10, None, &opts).await.expect("ctx");
    let second = service.build_context(10, None, &opts).await.expect("ctx");
    assert_eq!(first, second);
}

/// Ф83.3 (clean-room): `post_compact=true` детерминированно упаковывает целые строки
/// по приоритету `gotcha/error (900) > decision (500) > slot (400) > memory (200)`
/// без LLM и с pointer-фолбэком `- [ptr] key=...` при нехватке бюджета.
#[tokio::test]
async fn post_compact_priority_whole_lines_and_pointer_fallback() {
    use ob2h::lifecycle::{LessonSaveRequest, LessonsService, SlotsService};

    let db = Database::in_memory().expect("db");
    let service = MemoryService::new(db.clone(), Arc::new(FixedEmbedder::new(2)));

    // 1. Засеиваем 4 класса кандидатов: gotcha-урок, decision-память, pinned-слот, длинная обычная память
    let lessons = LessonsService::new(db.clone());
    lessons
        .save(LessonSaveRequest {
            content: "Не держи SQLite WAL lock во время сетевого вызова".to_string(),
            context: Some("db".to_string()),
            confidence: Some(0.95),
            project: Some("proj_c".to_string()),
            tags: vec!["gotcha".to_string()],
            source: Some("manual".to_string()),
            source_ids: vec![],
            actor: "test".to_string(),
            tool: "lesson_save".to_string(),
        })
        .expect("lesson save");

    service
        .save(
            "ADR-9: синхронизация идёт gzip-бандлами через SSH без открытых портов",
            Some("decision:sync-bundles"),
            "decision",
            0.9,
            "chat",
            Some("proj_c"),
        )
        .await
        .expect("decision save");

    let slots = SlotsService::new(db.clone());
    slots
        .create(
            "pending_items",
            "Закрыть Фазу 83 и прогнать clippy",
            Some(500),
            Some("текущие задачи"),
            true,
            "project",
            Some("proj_c"),
            "test",
            "slot_create",
        )
        .expect("slot create");

    let long_mem = format!("Обычный длинный факт про проект {}", "я".repeat(260));
    service
        .save(&long_mem, Some("mem:long-fact"), "general", 0.8, "chat", Some("proj_c"))
        .await
        .expect("mem save");

    // 2. Достаточный бюджет: проверяем строгий порядок gotcha > decision > slot > memory
    let opts_full = ContextOptions {
        max_chars: Some(2048),
        project: Some("proj_c".to_string()),
        post_compact: true,
        ..Default::default()
    };
    let full1 = service.build_context(30, None, &opts_full).await.expect("post_compact");
    let full2 = service.build_context(30, None, &opts_full).await.expect("post_compact 2");
    assert_eq!(full1, full2, "post_compact обязан быть 100% детерминированным");
    assert!(full1.starts_with("<agent_memory mode=\"post_compact\">"), "{full1}");

    let p_gotcha = full1.find("[gotcha]").expect("gotcha");
    let p_decision = full1.find("[decision]").expect("decision");
    let p_slot = full1.find("[slot:pending_items]").expect("slot");
    let p_mem = full1.find("mem:long-fact").expect("memory");
    assert!(
        p_gotcha < p_decision && p_decision < p_slot && p_slot < p_mem,
        "нарушен порядок приоритетов gotcha > decision > slot > memory:\n{full1}"
    );

    // 3. Тесный бюджет (360 симв.): gotcha + decision + slot помещаются, а длинная mem:long-fact
    // НЕ режется посередине, а уходит в pointer-фолбэк `- [ptr] key=mem:long-fact (general)`!
    let opts_tight = ContextOptions {
        max_chars: Some(360),
        project: Some("proj_c".to_string()),
        post_compact: true,
        ..Default::default()
    };
    let tight = service.build_context(30, None, &opts_tight).await.expect("tight");
    assert!(
        tight.chars().count() <= 360,
        "бюджет превышен ({}):\n{tight}",
        tight.chars().count()
    );
    assert!(tight.contains("[gotcha]"), "gotcha обязан войти первым:\n{tight}");
    assert!(tight.contains("[decision]"), "decision обязан войти:\n{tight}");
    assert!(
        tight.contains("- [ptr] key=mem:long-fact (general)"),
        "длинная память должна стать pointer-фолбэком без обрезки посередине:\n{tight}"
    );
    assert!(!tight.contains("яяяяя"), "обрезка посередине строки запрещена:\n{tight}");
}
