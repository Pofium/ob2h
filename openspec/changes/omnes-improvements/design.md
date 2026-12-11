# Design: Omnes Improvements (`omnes-improvements`)

Продолжение нумерации фаз `PLAN_v2.0.md` + `asm-ast` (занято до Ф78/78b → **Фазы 79–83**).
Версия схемы БД: **v13 → v14 (M14)** (строго аддитивно). Версия `AST_EXTRACTOR_VERSION`: **46 → 47**.
Контракт MCP: **57 → 59** инструментов (2 новых аддитивных, 0 сломанных сигнатур).

---

## 1. Миграция БД M14 (`src/db/schema.rs`)

Текущая `SCHEMA_VERSION = 13`. В `graph_edges` сейчас есть `contexts TEXT`, но нет `meta TEXT`; в `graph_nodes` нет `meta TEXT`. Чтобы не ломать существующих читателей `graph_edges.contexts` и поддержать `also_seen` + семантические метаданные узлов (`rationale`, `author`, `source_url`):

```sql
-- MIGRATION_V14 (v2.1, Ф80.2): метаданные рёбер (also_seen при коллизиях)
-- и семантические метаданные узлов (shrink guard).
ALTER TABLE graph_edges ADD COLUMN meta TEXT;
ALTER TABLE graph_nodes ADD COLUMN meta TEXT;
```

- Обратная совместимость: оба столбца `NULL` по умолчанию; миграция выполняется мгновенно (метаданные SQLite без переписывания ~882k строк в живой БД).
- Покрывается тестом `tests/test_migration_m14.rs` (свежая БД + апгрейд с v13 + идемпотентность + `ob2h migrate --dry-run`).

---

## 2. Фаза 79 — P0 Bugfix (`parse_html`) + Skills Guardrail & CI

### 2.1. `parse_html` кириллица (`src/project/ast.rs`, `src/project/scanjob.rs`)
- В рабочем дереве уже есть фикс `src/project/ast.rs`: `blank_html_comments(&self, content)` заменяет `<!-- ... -->` байт-в-байт пробелами с сохранением `\n` (длина и смещения `clean == content`), а `safe_byte_index(content, tag_start)` страхует срез от попадания внутрь многобайтового UTF-8 символа.
- Задача Фазы 79:
  1. Проверить все `parse_*` в `ast.rs` на отсутствие других паттернов «офсет от одной строки → срез другой» (аудит подтвердил: `replace_all` с последующим срезом по `content` был только в `parse_html`).
  2. Добавить unit-тест в `src/project/ast.rs` (или `tests/test_ast_langs.rs`) с кириллическим HTML + многострочным кириллическим комментарием → проверка узла `el:<rel>#элемент` и точного `line_start`.
  3. Добавить e2e-тест в `tests/test_scan_full.rs`: `ScanJobManager` на мини-проекте с кириллическим `.html` и `.blade.php` завершается `ScanJobStatus::Done` (без `Failed("panic ...")`).

### 2.2. Guardrail-скилл `ob2h-mcp-v2-guard` и CI-валидация (`skills/`, `scripts/skills-ci/`)
- Скопировать `ob2h-mcp-v2-guard` из `C:\Projects\omnes-improvements\integration-kits\ob2h\skills\ob2h-mcp-v2-guard/` в `skills/ob2h-mcp-v2-guard/` (MIT):
  - актуализировать контракт на **59 инструментов** (`doc_section`, `project_pr_impact`, `format=mermaid`, `after_ms`, `post_compact`, `scope`, `max_tokens`, `min_confidence`, Mute Node `node_id`);
  - добавить `skills/ob2h-mcp-v2-guard/references/migration.md` (таблица `v1.x → v2.1` + конвенция стабильных ключей `decision:<subject>`).
- Скопировать `validate-skills.js`, `run-evals.js`, `lib/` из `integration-kits/ob2h/tools/` в `scripts/skills-ci/` (сохранить MIT attribution).
- Адаптация `scripts/skills-ci/lib/skill-lint.js` под реальный репозиторий `ob2h`:
  - **Профиль `harness`** (существующие 20 адаптеров IDE/агентов: `claude-code`, `codex`, `cursor`, `ob2h`, `ralph-loop` и т.д.): обязательный валидный YAML frontmatter (`name == dir`, kebab-case, `description <= 1024`, положительный триггер `Use when/for/before/after/during`), отсутствие битых ссылок; освобождены от 6 английских секций (`SECTION_EXEMPT_SKILLS` с явным обоснованием).
  - **Профиль `engineering`** (`ob2h-mcp-v2-guard` и все новые скиллы из `agent-skills`): полная проверка 6 секций (`Overview`, `When to Use`, `Process`, `Common Rationalizations`, `Red Flags`, `Verification`).
  - **Tier-2 collision check** (`node scripts/skills-ci/run-evals.js --collisions`): pairwise cosine similarity описаний всех скиллов в `skills/*` строго `< 0.75` (0 ERROR).
- Подключить CI-джобу в `.github/workflows/ci.yml` (`node scripts/skills-ci/validate-skills.js` + collision check + `cargo test` + `cargo clippy`).

---

## 3. Фаза 80 — Хирургическое обогащение AST-графа и фиксы резолвера (S5)

### 3.1. `Rationale` & Doc-Ref узлы (`src/project/ast.rs`, `src/project/ast_backend.rs`, `src/graph/analytics.rs`, `src/ralph/mod.rs`)
- Новый префикс в `NODE_TYPE_BY_PREFIX` (`src/project/ast.rs:1300`): `("rationale:", "Rationale")`.
- Паттерны маркеров в комментариях (однострочных `//`, `#` и блочных `/* ... */`):
  - `(?:WHY|SAFETY|INVARIANT)\s*:\s*(.+)`
  - `\bADR-(\d+)\b` (при наличии осмысленного контекста в комментарии)
- Точка извлечения:
  - Общая функция `extract_rationale_nodes(rel_path: &str, content: &str, file_node_id: &str, out: &mut AstScanResult)` вызывается после сбора символов файла (как из `ts::map_tree`, так и из regex-ветки `AstCodeExtractor::parse_file` для кодовых языков — гарантированный паритет `treesitter` ↔ `regex`!).
  - При обходе CST tree-sitter (под фичей `treesitter`) комментарии берутся непосредственно из узлов `line_comment` / `block_comment` / `comment` (исключает ложные срабатывания внутри строковых литералов!); в regex-фолбэке — построчный сканер, игнорирующий строковые литералы.
  - Создаётся `AstNode { node_id: format!("rationale:{rel_path}:{line}"), label: short_tag, node_type: "Rationale", description: full_comment_text, file_path: rel_path, line_start: line, line_end: end_line }`.
  - Привязка к символу: ищется первый символ (`SYMBOL_TYPES`) в том же файле с `sym.line_start >= end_line && sym.line_start - end_line <= 5` (пропуская пустые строки и атрибуты/декораторы); если найден → `AstEdge { source: rationale_id, target: sym.node_id, label: "EXPLAINS", provenance: "SYNTAX" }`; иначе → `EXPLAINS` к `file:{rel_path}`.
- **ADR-AST-5 (инвариант `callpath.rs`):** `Rationale` НЕ добавляется в `SYMBOL_TYPES`, `EXPLAINS` НЕ добавляется в `USAGE_EDGE_LABELS`.
- **Потребители:**
  - `src/graph/analytics.rs::analyze_impact`: добавить поле `rationales: Vec<RationaleNote>` в `ImpactReport` (запрос входящих рёбер `label = 'EXPLAINS'` для `target_pk` и всех `affected_nodes`), выводить секцию `### 💡 Обоснования (Rationale)` в `markdown_summary`.
  - `src/ralph/mod.rs::context`: подтягивать `Rationale`-узлы проекта, связанные с символами задачи / `reuse_candidates`, в блоки `<invariants>` (full) и `<critical_invariants>` (lite).

### 3.2. Collision-Preserving `also_seen` + Same-ID Semantic Shrink Guard (`src/project/mod.rs`)
1. **Ранги происхождения рёбер:**
   ```rust
   fn provenance_rank(p: &str) -> u8 {
       match p {
           "SYNTAX" | "EXTRACTED" | "ast" => 4,
           "RESOLVED" => 3,
           "manual" | "llm" => 3,
           "HEURISTIC" | "INFERRED" => 2,
           "GIT_HISTORY" => 1,
           _ => 0,
       }
   }
   ```
   При вставке ребра в `scan_project_inner` (`src/project/mod.rs:834`):
   - Проверяем существующую строку `(source_id, target_id, label)`.
   - Если её нет → обычный `INSERT`.
   - Если есть: сравниваем `provenance_rank(new)` и `provenance_rank(old)`.
     - Победитель занимает активные поля `provenance`, `confidence`, `weight`, `contexts`.
     - Проигравший `{provenance, confidence, context}` добавляется в JSON-массив `meta.also_seen` (дедуп по `(provenance, context)`, кап 10 записей).
2. **Same-ID Semantic Protection + Shrink Guard (`src/project/mod.rs:689-781`):**
   - Определение семантического узла:
     `provenance NOT IN ('SYNTAX', 'ast', 'EXTRACTED') OR (meta IS NOT NULL AND (meta LIKE '%"rationale"%' OR meta LIKE '%"author"%' OR meta LIKE '%"source_url"%'))`.
   - **Фикс инкрементального DELETE (L718 и L706):** добавить условие `AND provenance = 'SYNTAX' AND (meta IS NULL OR (meta NOT LIKE '%"rationale"%' AND meta NOT LIKE '%"author"%' AND meta NOT LIKE '%"source_url"%'))`.
   - **Фикс коллизии `node_id` (L746):** перед upsert AST-узла проверить, есть ли в `graph_nodes` семантический узел с таким `node_id`. Если да — AST-узел получает детерминированный `node_id = format!("{}:ast", node.node_id)` (и соответствующие локальные ссылки рёбер в `node_id_to_pk` маппятся на новый `pk`), а исходный семантический узел не перезаписывается.
   - **Shrink Guard:** в начале транзакции `scan_project_inner` считаем `sem_before = SELECT COUNT(*) FROM graph_nodes WHERE project_id = ?1 AND <is_semantic> AND deleted_at IS NULL`. Перед `tx.commit()` считаем `sem_after`. Если `sem_after < sem_before` и не передан `force = true` → откат транзакции (`return Err(...)`) с понятным сообщением.
   - Протянуть опциональный `force: bool` (дефолт `false`) в `scan_project_with_opts` (сохраняя старую сигнатуру `scan_project` для обратной совместимости).

### 3.3. Фиксы резолвера и File Size Cap (`src/project/ast.rs`, `src/project/ast_backend.rs`)
1. **YAML/Config data guard (`src/project/ast.rs::resolve_calls`, L8703):**
   - Вспомогательная функция `is_data_config_path(rel_path: &str) -> bool` возвращает `true` для `.yml`, `.yaml`, `.json`, `.toml`.
   - При построении `by_name` пропускать узлы с `is_data_config_path(&n.file_path)` — кодовые вызовы никогда не резолвятся в ключи/схемы `docker-compose.yml` или `openapi.yaml`.
2. **Python lexical shadowing (`src/project/ast_backend.rs::map_python`, L784):**
   - Заменить слепой вызов `collect_call_sites_standalone` (или отфильтровать его результаты) CST-проходом `collect_python_call_sites(root, src, rel_path, out)` со стеком локальных областей видимости `Vec<HashSet<String>>`:
     - Вход в `function_definition`: в родительский скоуп добавить имя вложенной функции (если это не top-level); в новый дочерний скоуп добавить все `identifier` из `parameters` (включая `default_parameter`, `typed_parameter`, `list_splat_pattern`, `dictionary_splat_pattern`).
     - Вход в `lambda`: в новый дочерний скоуп добавить все параметры `lambda_parameters`.
     - Внутри тела: при узле `call` извлекать `function` child:
       - если `identifier` (`foo()`) и имя есть в текущем стеке локальных скоупов (и это не top-level определение модуля) → **пропустить** (локально затенено!);
       - если `attribute` (`obj.method()`) → сохранить `CallSite { qualifier: Some(obj), name: method }` (с проверкой `PY_CALL_SKIP`).
3. **Единый `OB2H_AST_MAX_FILE_BYTES` (`src/project/ast.rs:1416, 2348`):**
   - Функция `effective_max_file_bytes(spec_cap: usize) -> usize`:
     - если задан env `OB2H_AST_MAX_FILE_BYTES`: `0` → `NO_CAP`, иначе парсимое `usize`;
     - если env не задан: `if spec_cap == NO_CAP { DEFAULT_CAP_BYTES } else { spec_cap }` (то есть `2 MiB` для всех языков, `5 MiB` для `.ipynb`).
   - Обновить `AST_EXTRACTOR_VERSION` с `"46"` на `"47"`.

---

## 4. Фаза 81 — Аддитивные MCP-инструменты и Mermaid (S5, P2-5)

### 4.1. `doc_section` (MCP #58)
- **Модуль:** новый `src/project/doc_section.rs` (чистая логика без зависимостей) + регистрация в `src/mcp/tools.rs` и `src/mcp/server.rs`.
- **Сигнатура MCP:**
  ```json
  {
    "path": "Относительный путь к Markdown-файлу внутри проекта",
    "heading": "Заголовок секции (точное или case-insensitive совпадение, без ведущих #)",
    "id": "ID проекта (опционально — активный проект)"
  }
  ```
- **Алгоритм:**
  1. Разрешить `project_root` по `id` (или активный проект).
  2. Confinement: `canonicalize(project_root.join(path))` обязан начинаться с `canonicalize(project_root)`; отказ на `..` / абсолютных внешних путях / не-текстовых файлах → `[Error] путь выходит за пределы проекта`.
  3. Линейный построчный парсер Markdown:
     - пропуск YAML frontmatter (`---` на строке 1 до закрывающего `---`/`...`);
     - трекинг CommonMark fenced code blocks (`` ``` `` / `~~~`, длина закрывающего >= открывающего, тот же маркер);
     - вне fences: разбор ATX-заголовков `^(#{1,6})\s+(.+?)\s*#*$`;
     - захват от совпавшего заголовка уровня `L` до следующего заголовка уровня `<= L` (или EOF).
  4. Прогон результата через `crate::lifecycle::redact::redact_for_capture(&ctx.db, &section)`.
  5. При отсутствии совпадения → `[Error] заголовок «...» не найден в <path>. Доступные заголовки: ...`.

### 4.2. `project_pr_impact` (MCP #59)
- **Модуль:** расширение `src/graph/analytics.rs` (`analyze_pr_impact`) + регистрация в `src/mcp/tools.rs` / `src/mcp/server.rs`.
- **Сигнатура MCP:**
  ```json
  {
    "id": "ID проекта (опционально — активный)",
    "base_ref": "Базовая git-ссылка (например main, HEAD~1, SHA)",
    "head_ref": "Целевая git-ссылка (дефолт: HEAD)",
    "min_confidence": "Порог confidence рёбер 0.0–1.0 (дефолт: 0.5)",
    "format": "markdown (дефолт) | mermaid"
  }
  ```
- **Безопасность:** валидация `base_ref` / `head_ref` — запрет строк, начинающихся с `-`, и недопустимых символов (только `[A-Za-z0-9._/~^@-]`), передача в `git -C <root> diff --name-only <base>..<head> --` через массив аргументов (`Command::args`, без shell).
- **Агрегация:**
  1. `changed_files` из `git diff --name-only`.
  2. Из `graph_nodes` (проект `id`, `file_path IN changed_files`, `node_type IN SYMBOL_TYPES`) выбираем все задетые символы (и сами `File`-узлы для `CO_CHANGES_WITH`).
  3. Для каждого узла вызываем `GraphAnalytics::analyze_impact(..., depth=2, min_confidence)`.
  4. Агрегируем и дедуплицируем:
     - `affected_symbols` (с максимальным уровнем риска);
     - `required_tests` (`TESTED_BY`, `kind_detail='test'`);
     - `forgotten_cochanges`: все `CO_CHANGES_WITH`-соседи изменённых файлов, которых **нет** в `changed_files`;
     - `rationales`: все `Rationale`-узлы (`EXPLAINS`) для изменённых и затронутых символов.
  5. При `format = "mermaid"` добавляем блок `flowchart LR` (изменённые файлы → затронутые узлы + тесты + забытые co-changes).

### 4.3. `format = "mermaid"` в `project_call_path`
- Аддитивный опциональный параметр `format: "markdown" | "mermaid"` (дефолт `"markdown"`) в `src/mcp/tools.rs:392` и рендерер `render_mermaid(...)` в `src/graph/callpath.rs`.
- Экранирование меток Mermaid: замена `"` → `'`, `[]()` в кавычках `n0["label (file:line)"]`, валидные идентификаторы узлов `n0..nK`.

---

## 5. Фаза 82 — Bench Gate, Multi-Hop Golden и `PprWeightsConfig` (S2)

### 5.1. Расширенный `tests/fixtures/graph_golden.jsonl` (24 кейса)
- Вынести детерминированный генератор граф-фикстуры в `pub fn seed_graph_golden_fixture(db: &Database) -> anyhow::Result<()>` в `src/cli/bench.rs` (переиспользуется и `tests/test_graph_golden.rs`, и `cli_run_all`).
- Состав графа-фикстуры (~30 узлов, 5 кластеров):
  - `CALLS`: 2-hop и 3-hop цепочки (`run_server → parse_source → validate_token → verify_hmac`);
  - `IMPLEMENTS`: интерфейс/трейт → реализации → вызовы (`AuthProvider ← JwtAuth → decode_claims`);
  - `CO_CHANGES_WITH`: парные файлы без прямого AST-вызова (`api/handler.rs ↔ migrations/004_users.sql ↔ client/users.ts`);
  - `QUERIES_TABLE`: сервис → таблица → другой сервис (`billing_service → table:invoices ← audit_exporter`);
  - `EXPLAINS` (`Rationale`): символ ← `Rationale` (`retry_backoff ← WHY: 429 jitter ADR-42`);
  - Контрольные анти-ловушки: шум-хаб с `in_degree >= 8` + `SUPERSEDED`-узел (проверка `superseded_leaked == 0`).
- **24 кейса** в `tests/fixtures/graph_golden.jsonl` (вшивается `include_str!` для `ob2h bench all` на чистой машине без внешнего файла).
- В `cli_run_all` (`src/cli/bench.rs:730`) добавить:
  - секцию `graph_golden` (`cases`, `recall_at_5`, `multi_hop_recall_at_10`, `mrr`, `p95_ms`, `superseded_leaked`, `gate_pass`);
  - секцию `optimize`:
    - `composite_score = 0.5 * recall@5 + 0.3 * mrr + 0.2 * multi_hop_recall@10` (если `golden.jsonl` есть — `recall@5`/`mrr` из `search`, иначе из `graph_golden`);
    - `p95_ms` и `floor_guard_ok = p95_ms <= 50.0`.

### 5.2. `OB2H_BENCH_GATE` on-by-default и ретрай на таймауте (`src/config.rs`, `src/dream/bench_gate.rs`)
- В `src/config.rs`:
  ```rust
  let bench_gate_enabled = match env::var("OB2H_BENCH_GATE") {
      Ok(v) => v == "1" || v.eq_ignore_ascii_case("true"),
      Err(_) => data_dir.join("bench").join("golden.jsonl").is_file(),
  };
  ```
- В `src/dream/bench_gate.rs`:
  - Добавить `pub const QUICK_CASES_RETRY: usize = 8;` и поле `pub retried: bool` в `GateVerdict` (с `to_json()`).
  - При `Err(_)` (таймаут на `QUICK_CASES = 15`): если `quick.len() > QUICK_CASES_RETRY`, логировать warning и выполнить 1 ретрай на `&quick[..QUICK_CASES_RETRY]` с тем же `bench_gate_timeout_ms`.
  - Повторный таймаут → `outcome = "timeout"`, `retried = true`, **без** отката и без изменения `bench:last`.

### 5.3. `PprWeightsConfig` (`src/graph/pagerank.rs`, `src/graph/repomap.rs`, `src/config.rs`)
- Структура `PprWeightsConfig` (`Serialize, Deserialize, Clone, Debug`) с `Default`, совпадающим с текущими константами:
  ```rust
  #[derive(Debug, Clone, Serialize, Deserialize)]
  #[serde(default)]
  pub struct PprWeightsConfig {
      pub damping: f64,             // 0.85, clamp [0.5, 0.85]
      pub cap_access: f64,          // 3.0
      pub lambda_memory: f64,       // 0.015
      pub edge_type_weights: PprWeights, // DEFAULT_PPR_WEIGHTS
      pub elbow_ratio: f64,         // 0.15
      pub elbow_drop_ratio: f64,    // 0.50
      pub working_set_boost: f64,   // 1.20
      pub rrf_k: f64,               // 60.0
  }
  ```
- Загрузка: `PprWeightsConfig::load_from_path(path)` — по расширению `.json` через `serde_json::from_str`, иначе через `toml::from_str` (`toml = "0.9"` уже в `Cargo.toml`); валидация на `is_finite()` и положительные диапазоны.
- Env: `OB2H_PPR_WEIGHTS_FILE` в `Settings` (приоритет: файл → legacy env `OB2H_PPR_WEIGHTS`/`OB2H_PPR_DAMPING` если заданы поверх дефолта → `Default`).
- Обновить `apply_elbow_cutoff_with_ratios`, `compute_usage_edge_weight_with_cfg`, `ppr_search_inner`, `search_hybrid_hits` (`rrf_k`), сохраняя старые публичные функции-обёртки для 100% обратной совместимости.
- Положить эталонный `docs/ppr_weights.example.toml` для запуска `Ralph Optimize`.

---

## 6. Фаза 83 — Ralph Layer, Timeline, Post-Compaction & Harness Guards

### 6.1. `src/ralph/mod.rs`
- `const KINDS: [&str; 6] = ["hypothesis", "gotcha", "decision", "constraint", "deferred", "doubt_review"];` (L456).
- `auto_verdict` (L45) — **без изменений** (ADR-K4).
- В `RalphService::context` (`mode == "lite"`): собрать топ-3 критических инварианта (`Rationale`-узлы с `SAFETY`/`INVARIANT`/`ADR-` + `ralph_findings` с `kind = 'constraint'` или `meta LIKE '%CARVE_OUT%'`) и склеить в **1 строку** (≤ 240 символов) внутри `<critical_invariants>...</critical_invariants>` (выводится и в `lite`, и в `full`).

### 6.2. Epoch-ms курсор в `memory_timeline` (`src/lifecycle/timeline.rs`, `src/mcp/tools.rs`, `src/mcp/server.rs`)
- Clean-room реализация (без кода `context-mode`):
  - Парсинг `timestamp` (RFC3339) → `Option<i64>` (`DateTime::parse_from_rfc3339(ts).ok().map(|dt| dt.timestamp_millis())`).
  - Функция `pub fn window_after_ms(entries: &[SessionEntry], after_ms: i64, limit: usize) -> (Vec<&SessionEntry>, Option<i64>)`:
    - фильтрует записи с `ts_ms > after_ms`, сортирует стабильно по `(ts_ms, source_ref)`, берёт первые `limit.clamp(1, 50)`, возвращает `(slice, last_ts_ms)`.
  - В `memory_timeline` MCP-схеме добавить опциональные поля `after_ms: integer` и `limit: integer` (дефолт 10, макс 50). В ответ при `after_ms` добавлять футер `<!-- next_after_ms: <ms> -->` (и в тексте `next_after_ms=<ms>`).

### 6.3. Детерминированный `post_compact=true` в `memory_context` (`src/memory/service.rs`, `src/mcp/tools.rs`)
- Clean-room реализация budgeted greedy compaction (без LLM и без копирования кода ELv2):
  - Добавить `pub post_compact: bool` (дефолт `false`) в `ContextOptions` и в MCP-схему `memory_context`.
  - Константы приоритетов: `W_GOTCHA_ERROR = 900.0`, `W_DECISION = 500.0`, `W_SLOT = 400.0`, `W_MEMORY = 200.0`, `POST_COMPACT_DEFAULT_BUDGET = 2048`, `POINTER_RESERVE = 320`.
  - Сбор кандидатов:
    - активные `lessons` (категория `gotcha/error` → 900) и `memories` с `category IN ('gotcha','error','bug')` → 900;
    - `memories` с `category = 'decision'` → 500;
    - `slots` (pinned проекта) → 400;
    - прочие релевантные `memories` (по FTS/importance) → 200.
  - Скор: `base_weight * importance.clamp(0.2, 1.0) * exp(-age_days / half_life)`.
  - Жадная упаковка целых строк (без обрезки строки посередине!):
    - если целая строка помещается в `remaining` (учитывая резерв под указатели при переполнении) → вставляем целиком;
    - иначе — вставляем компактный указатель `- [ptr] key=<key> (<kind>)` (если помещается в оставшийся бюджет).
  - Блок обёрнут в `<agent_memory mode="post_compact">...</agent_memory>`.

### 6.4. PreToolUse Graph-First Guard в плагинах (`plugins/ob2h/`, `plugin/dsh-ob2h/`, `plugin/ob2h/`)
- **`plugins/ob2h/` (Claude Code / ZCode):**
  - Добавить `plugins/ob2h/hooks/hooks.json` (`PreToolUse` matcher `Read|Grep`, `PostToolUse` matcher `mcp__ob2h__project_(graph_search|context|report|impact)`, `SessionStart` matcher `compact`) + zero-dep скрипт `plugins/ob2h/hooks/graph_first_guard.mjs` (Node stdlib-only).
  - Состояние хранится в `<tmpdir>/ob2h-guard-<session_hash>.json`: `{ last_graph_ts, nudges, strict_denied }`.
  - Условия срабатывания (fail-open на любой ошибке):
    1. Целевой путь `Read`/`Grep` находится внутри каталога, зарегистрированного в `ob2h` (проверка через лёгкий маркер/env или read-only проверку `projects` в `OB2H_DATA_DIR/ob2h.db`, с кэшем TTL 60с).
    2. `now - last_graph_ts > 30 мин`.
    3. Граф не помечен `needs_update` (`last_scanned_at` присутствует).
    4. Если `OB2H_GUARD_STRICT=1` и `!strict_denied` → 1 вежливый отказ (exit 2 / JSON deny с подсказкой) + `strict_denied = true`.
    5. Иначе если `nudges < OB2H_GUARD_NUDGE_CAP` (дефолт 5) → soft-nudge (allow + systemMessage) + `nudges += 1`.
  - На `SessionStart:compact` → сброс `nudges = 0, strict_denied = false`.
- **`plugin/dsh-ob2h/` и `plugin/ob2h/`:**
  - В `plugin/dsh-ob2h/lib/guard.js` (и тест `plugin/dsh-ob2h/tests/guard.test.js`) и `plugin/ob2h/` — аналогичный лёгкий state-machine трекер (fail-open, zero-dep), инжектирующий 1-строчный soft-nudge в pre-step/system-note, если в проекте не было вызова графа за 30 мин (с капом `OB2H_GUARD_NUDGE_CAP=5` и сбросом на `on_pre_compress` / compact).

---

## 7. Команды проверки (`test_command` для Ralph Loop)

| Область | Команда |
|---|---|
| Базовый Rust-набор | `cargo test` |
| Полный AST + Tree-sitter | `cargo test --features treesitter` |
| Линтер | `cargo clippy --all-targets -- -D warnings` |
| Точечный HTML/AST | `cargo test --features treesitter --test test_ast_langs --test test_scan_full` |
| Точечный Bench/Golden | `cargo test --test test_graph_golden --test test_pagerank --test test_bench` |
| Точечный Ralph/Timeline/MCP | `cargo test --test test_ralph --test test_lifecycle_timeline --test test_mcp --test test_graph_analytics_impact` |
| Python-плагин (контракт 59 тулзов) | `python -m unittest discover -s plugin/tests` |
| DSH-плагин | `node --test plugin/dsh-ob2h/tests/plugin.test.js plugin/dsh-ob2h/tests/provider.test.js plugin/dsh-ob2h/tests/rpc.test.js` |
| Скиллы CI (Tier-1 + Tier-2) | `node scripts/skills-ci/validate-skills.js && node scripts/skills-ci/run-evals.js --collisions` |
| Интеграционный bench gate | `cargo run --release -- bench all --json` |

---

## 8. Риски и митигация

| Риск | Митигация |
|---|---|
| Ложные `Rationale`-узлы внутри строковых литералов / тестовых фикстур | В `treesitter`-пути извлекаем строго из comment-узлов CST; в regex-пути — пропуск строк/кавычек; длина комментария ограничена 500 симв. |
| Регрессия `test_mcp` / `plugin/tests` при росте тулзов 57→59 | Явная задача обновления снапшота `tools/list`, Python-контракта и `CHANGELOG.md` в Фазе 81 |
| Поломка живой БД (~882k узлов) при M14 или рескане | M14 — только `ALTER TABLE ... ADD COLUMN ...` (nullable, без перестройки таблиц); отдельный smoke-тест на копии живой БД с проверкой 0 потерь семантических узлов |
| `OB2H_BENCH_GATE` on-by-default замедлит тесты или CI | В тестах `tempdir` не содержит `golden.jsonl` → гейт автоматически off; при наличии `golden.jsonl` есть kill-switch `OB2H_BENCH_GATE=0` и таймаут-бюджет |
| Смешение ELv2-кода `context-mode` | В `timeline.rs` и `memory/service.rs` пишем 100% оригинальный Rust по открытому описанию алгоритмов (`docs/05-context-mode.md`), не открывая `vendor/context-mode/src/` |
| Инъекция аргументов git в `project_pr_impact` | Белый список символов git-ref + запрет ведущего `-` + `Command::args` без shell |

**Отвергнутые альтернативы (лестница минимальности):**
- Перевод `graph_edges.contexts` в JSON вместо M14 `meta` — отвергнуто, ломает существующих читателей строкового `contexts` и UI viewer.
- Автоматическое `decision` upsert-магией по NLP-субъекту — отвергнуто (ступень 2: `memory_save` уже делает upsert по стабильному `key`; достаточно конвенции `decision:<subject>` в `ob2h-mcp-v2-guard`).
- Зависимость на внешний `mermaid`-валидатор или HTML-шаблонизатор — отвергнуто (ступень 3: stdlib-генерация чистого `flowchart LR` в 30 строк Rust).
