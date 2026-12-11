# Tasks: Omnes Improvements (`omnes-improvements`)

- **Ralph run:** `rrun_080373ab5dbb981d` (`project_id=ob2h`, `feature_slug=omnes-improvements`)
- **Порядок выполнения:** строго сверху вниз (Волна P0 → Волна P1 → Волна P2). На каждую задачу: `ralph_context` → правка → `test_command` → `ralph_iteration` (ADR-K4).
- **Нумерация:** продолжает `PLAN_v2.0.md` и `asm-ast` (Ф78/78b) → **Фазы 79–83**.

---

## Фаза 79 (Волна P0) — Bugfix `parse_html` + Guardrail-скилл + Skills CI

- [x] **T-79.1** Зафиксировать фикс `parse_html` для HTML/Blade с кириллическими комментариями (P0-6): проверить WIP в `src/project/ast.rs` (`blank_html_comments` + `safe_byte_index`), убедиться в отсутствии аналогичных срезов по `content` в других `parse_*`, добавить unit-тест (`<p>Привет</p><!-- кириллический комментарий --><div id="элемент">тест</div>` → узел `el:<rel>#элемент`, точный `line_start`) и e2e-тест `project_scan` (`ScanJobManager` → `ScanJobStatus::Done`).
  - *Файлы:* `src/project/ast.rs`, `tests/test_ast_langs.rs`, `tests/test_scan_full.rs`
  - *test_command:* `cargo test --features treesitter --test test_ast_langs --test test_scan_full`
  - *ladder_rung:* `minimal`

- [x] **T-79.2** Внедрить guardrail-скилл `skills/ob2h-mcp-v2-guard/SKILL.md` + `references/migration.md` (из `integration-kits/ob2h/skills/ob2h-mcp-v2-guard/`, обновить контракт под актуальные 57→59 тулзов, добавить `doc_section`, `project_pr_impact`, `after_ms`, `post_compact`, `format=mermaid`, конвенцию `decision:<subject>`).
  - *Файлы:* `skills/ob2h-mcp-v2-guard/SKILL.md`, `skills/ob2h-mcp-v2-guard/references/migration.md`
  - *test_command:* `node scripts/skills-ci/validate-skills.js`
  - *ladder_rung:* `reuse`

- [x] **T-79.3** Перенести и адаптировать CI-валидатор скиллов (`validate-skills.js`, `run-evals.js`, `lib/` из `integration-kits/ob2h/tools/` с сохранением MIT copyright) в `scripts/skills-ci/`: профили `harness` (Tier-1 frontmatter + trigger для 20 существующих скиллов) и `engineering` (строгие 6 секций для `ob2h-mcp-v2-guard` и новых скиллов) + Tier-2 pairwise cosine collision check (`< 0.75`). Поправить описания существующих `skills/*/SKILL.md`, если есть ошибки frontmatter/коллизий. Добавить CI-проверку в `.github/workflows/ci.yml`.
  - *Файлы:* `scripts/skills-ci/*`, `skills/*/SKILL.md` (при необходимости), `.github/workflows/ci.yml`
  - *test_command:* `node scripts/skills-ci/validate-skills.js && node scripts/skills-ci/run-evals.js --collisions`
  - *ladder_rung:* `reuse`

**DoD Фазы 79:** HTML/Blade с кириллицей сканируется без паники (unit + e2e зелёные); все 21+ `skills/*/SKILL.md` валидны, 0 коллизий `>= 0.75`.

---

## Фаза 80 (Волна P1) — Обогащение AST-графа и фиксы резолвера (Синергия S5)

- [x] **T-80.1** Миграция БД **M14** (`SCHEMA_VERSION = 14`): добавить nullable `graph_edges.meta TEXT` и `graph_nodes.meta TEXT` в `src/db/schema.rs` + обновить `src/db/models.rs` (если нужно) + тест `tests/test_migration_m14.rs` (свежая БД, апгрейд с v13, идемпотентность).
  - *Файлы:* `src/db/schema.rs`, `src/db/models.rs`, `tests/test_migration_m14.rs`
  - *test_command:* `cargo test --test test_migration_m14 --test test_migration_m12`
  - *ladder_rung:* `minimal`

- [x] **T-80.2** Collision-preserving `also_seen` + Same-ID Semantic Shrink Guard в `src/project/mod.rs`:
  1. Ранговое слияние рёбер `SYNTAX > RESOLVED > HEURISTIC > GIT_HISTORY` с сохранением проигравшего в `graph_edges.meta.also_seen` (дедуп, кап 10);
  2. Инкрементальный DELETE по `file_path` трогает только `SYNTAX`-узлы без семантических метаданных;
  3. При коллизии `node_id` с существующим семантическим узлом (`manual`/`llm`/семантический `meta`) AST-узел получает детерминированный суффикс `:ast`;
  4. Shrink guard в транзакции: потеря семантических узлов без `force=true` откатывает транзакцию.
  - *Файлы:* `src/project/mod.rs`, `tests/test_project_graph.rs`
  - *test_command:* `cargo test --test test_project_graph --test test_incremental_scan`
  - *ladder_rung:* `minimal`

- [x] **T-80.3** `Rationale` & Doc-Ref узлы (`// WHY:`, `# WHY:`, `// SAFETY:`, `// INVARIANT:`, `ADR-\d+`):
  - Префикс `("rationale:", "Rationale")` в `NODE_TYPE_BY_PREFIX`;
  - Извлечение из CST comment-узлов (`src/project/ast_backend.rs`) + regex-фолбэк (`src/project/ast.rs`), ребро `EXPLAINS → <ближайший следующий символ | file>`;
  - Не добавлять `Rationale`/`EXPLAINS` в `SYMBOL_TYPES`/`USAGE_EDGE_LABELS` (`src/graph/callpath.rs`);
  - Отображение `Rationale`-обоснований в `GraphAnalytics::analyze_impact` (`src/graph/analytics.rs`).
  - *Файлы:* `src/project/ast.rs`, `src/project/ast_backend.rs`, `src/graph/analytics.rs`, `tests/test_ast_langs.rs`, `tests/test_graph_analytics_impact.rs`
  - *test_command:* `cargo test --features treesitter --test test_ast_langs --test test_graph_analytics_impact`
  - *ladder_rung:* `minimal`

- [x] **T-80.4** Фиксы резолвера и единый File Size Cap:
  1. YAML/config guard в `resolve_calls` (`src/project/ast.rs`): узлы из `.yml/.yaml/.json/.toml` не могут быть целью `CALLS`;
  2. Python lexical shadowing в `ts::map_python` (`src/project/ast_backend.rs`): трекинг параметров `def`/`lambda` и вложенных `def` подавляет ложные bare `CALLS` к внешним одноимённым функциям;
  3. Единый `OB2H_AST_MAX_FILE_BYTES` (дефолт `DEFAULT_CAP_BYTES = 2 MiB`, `0` = без лимита) для всех языков (закрывает 18 `NO_CAP`-языков);
  4. Бамп `AST_EXTRACTOR_VERSION` `"46"` → `"47"`.
  - *Файлы:* `src/project/ast.rs`, `src/project/ast_backend.rs`, `src/project/mod.rs`, `tests/test_ast_langs.rs`, `tests/test_phase71.rs`
  - *test_command:* `cargo test --features treesitter --test test_ast_langs --test test_phase71 --test test_ast_golden`
  - *ladder_rung:* `minimal`

**DoD Фазы 80:** M14 зелёный, `cargo test --features treesitter` зелёный (F1-гейты 70.11/71.7 не деградировали), 0 потерь семантических узлов при рескане.

---

## Фаза 81 (Волна P1/P2) — Аддитивные MCP-инструменты и Mermaid (Синергия S5, P2-5)

- [x] **T-81.1** MCP-инструмент `doc_section(path, heading, id?)` (#58): модуль `src/project/doc_section.rs` (confinement внутри `project.root_path`, YAML frontmatter, CommonMark code fences ```` ``` ````/`~~~`, ATX-заголовки, `redact_for_capture`, подсказка заголовков при промахе) + регистрация в `src/mcp/tools.rs` и `src/mcp/server.rs` + unit/MCP-тесты.
  - *Файлы:* `src/project/doc_section.rs`, `src/project/mod.rs`, `src/mcp/tools.rs`, `src/mcp/server.rs`, `tests/test_mcp.rs`
  - *test_command:* `cargo test --test test_mcp doc_section`
  - *ladder_rung:* `stdlib`

- [x] **T-81.2** MCP-инструмент `project_pr_impact(id?, base_ref, head_ref?, min_confidence?, format?)` (#59) + флаг `format=mermaid` в `project_call_path`:
  - Валидация git-ref (без аргумент-инъекций), `git diff --name-only <base>..<head>`, агрегация `analyze_impact`, `TESTED_BY`, забытые `CO_CHANGES_WITH` (вне diff), `Rationale`;
  - Рендерер `format=mermaid` (`flowchart LR` с экранированием меток) для `project_call_path` и `project_pr_impact`.
  - *Файлы:* `src/graph/analytics.rs`, `src/graph/callpath.rs`, `src/mcp/tools.rs`, `src/mcp/server.rs`, `tests/test_graph_analytics_impact.rs`, `tests/test_mcp.rs`
  - *test_command:* `cargo test --test test_graph_analytics_impact --test test_mcp`
  - *ladder_rung:* `reuse`

- [x] **T-81.3** Контракт-тесты 57 → 59 инструментов: обновить снапшот `tools/list` (`tests/test_mcp.rs`), Python-контракт плагина (`plugin/tests/`), описания `plugins/ob2h/` и запись в `CHANGELOG.md`.
  - *Файлы:* `tests/test_mcp.rs`, `plugin/tests/*`, `plugins/ob2h/.claude-plugin/plugin.json`, `plugins/ob2h/.zcode-plugin/plugin.json`, `CHANGELOG.md`
  - *test_command:* `cargo test --test test_mcp && python -m unittest discover -s plugin/tests`
  - *ladder_rung:* `minimal`

**DoD Фазы 81:** 59 MCP-инструментов проходят Rust и Python контракт-тесты; `doc_section` изолирован и редактирует секреты; `project_pr_impact` и `format=mermaid` покрыты тестами на реальном temp git-репо.

---

## Фаза 82 (Волна P0/P2) — Bench Gate, Multi-Hop Golden и `PprWeightsConfig` (Синергия S2)

- [x] **T-82.1** Расширить `tests/fixtures/graph_golden.jsonl` с 4 до **24 multi-hop кейсов** (2-hop и 3-hop по `CALLS`, `IMPLEMENTS`, `CO_CHANGES_WITH`, `QUERIES_TABLE`, `EXPLAINS`/`Rationale`, шум-хаб и `SUPERSEDED`-ловушка); вынести общий `seed_graph_golden_fixture` в `src/cli/bench.rs`; подключить секцию `graph_golden` и `optimize.composite_score` (`0.5*recall@5 + 0.3*mrr + 0.2*multi_hop_recall@10`, floor-guard `p95_ms <= 50`) в `ob2h bench all --json`.
  - *Файлы:* `tests/fixtures/graph_golden.jsonl`, `tests/test_graph_golden.rs`, `src/cli/bench.rs`
  - *test_command:* `cargo test --test test_graph_golden --test test_bench`
  - *ladder_rung:* `minimal`

- [x] **T-82.2** Усилить `src/dream/bench_gate.rs` и `src/config.rs`:
  1. `OB2H_BENCH_GATE` включён по умолчанию при наличии `data_dir/bench/golden.jsonl` (`OB2H_BENCH_GATE=0` — явный kill-switch);
  2. При таймауте на `QUICK_CASES = 15` выполнять 1 автоматический ретрай на `QUICK_CASES_RETRY = 8` (с флагом `retried: true`), сохраняя `timeout ≠ rollback`.
  - *Файлы:* `src/config.rs`, `src/dream/bench_gate.rs`, `tests/test_bench_gate.rs` (или юнит-тесты в `bench_gate.rs`)
  - *test_command:* `cargo test bench_gate`
  - *ladder_rung:* `minimal`

- [x] **T-82.3** Вынести гиперпараметры `U-PPR`/`RRF`/`Elbow` в `PprWeightsConfig` (TOML/JSON через `OB2H_PPR_WEIGHTS_FILE`, без новых зависимостей — `toml` уже в `Cargo.toml`): `damping`, `cap_access`, `lambda_memory`, `edge_type_weights`, `elbow_ratio`, `elbow_drop_ratio`, `working_set_boost`, `rrf_k`; добавить `docs/ppr_weights.example.toml` и прогнать валидацию `ob2h bench all --json`.
  - *Файлы:* `src/graph/pagerank.rs`, `src/graph/repomap.rs`, `src/graph/service.rs`, `src/memory/service.rs`, `src/config.rs`, `src/cli/bench.rs`, `docs/ppr_weights.example.toml`, `tests/test_pagerank.rs`
  - *test_command:* `cargo test --test test_pagerank --test test_repomap --test test_graph_golden`
  - *ladder_rung:* `reuse`

**DoD Фазы 82:** `ob2h bench all --json` выдаёт `graph_golden` (24 кейса, `multi_hop_recall@10 >= 0.85`, `p95_ms <= 50`) и `optimize.composite_score`; `PprWeightsConfig` загружается из TOML/JSON без регрессий; `bench_gate` on-by-default + retry покрыты тестами.

---

## Фаза 83 (Волна P1/P2) — Ralph Layer, Timeline, Post-Compaction и Graph-First Guard (Синергии S1, S2, S5, S6)

- [x] **T-83.1** `src/ralph/mod.rs`:
  1. В `ralph_context(mode="lite")` добавить 1-строчный `<critical_invariants>` (выжимка `Rationale`-узлов + `constraint`/`CARVE_OUT` findings, ≤ 240 симв.);
  2. Добавить `findings[].kind = "doubt_review"` в `KINDS` и описание `ralph_iteration` в `src/mcp/tools.rs`, сохранив `auto_verdict` неизменным (ADR-K4).
  - *Файлы:* `src/ralph/mod.rs`, `src/mcp/tools.rs`, `tests/test_ralph.rs`
  - *test_command:* `cargo test --test test_ralph`
  - *ladder_rung:* `minimal`

- [x] **T-83.2** `src/lifecycle/timeline.rs`: добавить clean-room epoch-ms курсор `after_ms` + `limit` и возврат `next_after_ms` в `memory_timeline` (стабильная пагинация при `pc ↔ vps` sync; старые `anchor`/`before`/`after` сохранены).
  - *Файлы:* `src/lifecycle/timeline.rs`, `src/mcp/tools.rs`, `src/mcp/server.rs`, `tests/test_lifecycle_timeline.rs`
  - *test_command:* `cargo test --test test_lifecycle_timeline`
  - *ladder_rung:* `stdlib`

- [x] **T-83.3** `src/memory/service.rs`: добавить clean-room режим `post_compact=true` в `memory_context` (детерминированная жадная упаковка целых строк без LLM: приоритеты `gotcha/error (900) > decision (500) > slot (400) > memory (200)`, затухание по давности, pointer-fallback при нехватке бюджета `max_chars`).
  - *Файлы:* `src/memory/service.rs`, `src/mcp/tools.rs`, `src/mcp/server.rs`, `tests/test_memory.rs`, `tests/test_context_v2.rs`
  - *test_command:* `cargo test --test test_memory --test test_context_v2`
  - *ladder_rung:* `stdlib`

- [x] **T-83.4** PreToolUse Graph-First Guard в плагинах:
  - `plugins/ob2h/hooks/hooks.json` + `plugins/ob2h/hooks/graph_first_guard.mjs` (soft-nudge `OB2H_GUARD_NUDGE_CAP=5`, сброс на `SessionStart:compact`, опциональный `OB2H_GUARD_STRICT=1`, fail-open, skip внешних файлов и `needs_update`);
  - `plugin/dsh-ob2h/lib/guard.js` (+ unit-тест) и `plugin/ob2h/` (мягкий трекер с капом и сбросом на `on_pre_compress`).
  - *Файлы:* `plugins/ob2h/hooks/*`, `plugin/dsh-ob2h/lib/guard.js`, `plugin/dsh-ob2h/index.js`, `plugin/dsh-ob2h/tests/guard.test.js`, `plugin/ob2h/__init__.py`, `plugin/tests/test_provider.py`
  - *test_command:* `node --test plugin/dsh-ob2h/tests/guard.test.js plugin/dsh-ob2h/tests/plugin.test.js && python -m unittest discover -s plugin/tests`
  - *ladder_rung:* `minimal`

- [x] **T-83.5** Финальная верификация и релизная готовность (`v2.1.0`):
  - Полный прогон `cargo test`, `cargo test --features treesitter`, `cargo clippy --all-targets`, `python -m unittest discover -s plugin/tests`, `node scripts/skills-ci/validate-skills.js`, `ob2h bench --mode all --json`;
  - Проверка обратной совместимости на копии живой БД `data/ob2h.db`: M14 проходит чисто, 0 потерь семантических узлов после рескана;
  - Актуализация `docs/ARCHITECTURE.md`, `CHANGELOG.md`, `PLAN.md` §6, `ralph_report` → `memory_save`.
  - *test_command:* `cargo test --features treesitter && cargo clippy --all-targets && python -m unittest discover -s plugin/tests && node scripts/skills-ci/validate-skills.js`
  - *ladder_rung:* `minimal`

**DoD Фазы 83 / всего цикла:** все тесты (Rust + Tree-sitter + Python + Node + Skills CI) зелёные, `clippy` 0 предупреждений, копия живой БД мигрирует и ресканируется без потерь, `ralph_report` закрыт.
