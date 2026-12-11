# Proposal: Omnes Improvements — синергетическое обогащение ob2h (`omnes-improvements`)

- **Ralph run:** `rrun_080373ab5dbb981d` (`project_id=ob2h`, `feature_slug=omnes-improvements`)
- **Источник требований:** `C:\Projects\omnes-improvements` (`docs/integration/ob2h.md`, `docs/08-applicability-matrix.md`, `docs/09-roadmap.md`, `docs/01-autoresearch.md`, `docs/03-gemini-skills.md`, `docs/04-agent-skills.md`, `docs/05-context-mode.md`, `docs/06-graphify.md`, `integration-kits/ob2h/`)
- **Участвующие синергии:** S1 (post-compact/timeline), S2 (Ralph Optimize + bench_gate + U-PPR), S3 (CI-валидация скиллов), S5 (хирургические AST/MCP доработки), S6/S7 (Graph-First Guard + `ob2h-mcp-v2-guard`) + дефект P0-6 (`parse_html` кириллица)
- **Целевой релиз:** `v2.1.0` (Фазы 79–83, продолжение `PLAN_v2.0.md` и `asm-ast` Ф78/78b)

## 1. Аудит As-Is (сверка с живым кодом `ob2h` через AST-граф)

Сверка спеки `omnes-improvements` против реального репозитория `c:\Projects\ob2h` (AST-скан: 197 файлов, 2434 узла, 4940 рёбер; `project_report`, `project_impact`, чтение исходников) выявила точные расхождения, учтённые в данном проекте:

| Параметр | В `omnes-improvements` | Факт в `c:\Projects\ob2h` | Решение в спеке |
|---|---|---|---|
| Версия крейта | `v2.0.3` | **`v2.0.1`** (`Cargo.toml`) | Базируемся на `2.0.1`, целевая версия — `2.1.0` |
| Схема БД | `v12 / M12` | **`v13 / M13`** (`src/db/schema.rs:5`) | Аддитивная миграция **M14** (`graph_edges.meta TEXT`) без ломки v13 |
| Число MCP-тулзов | `56+` | **`57`** (`src/mcp/tools.rs`, `CHANGELOG.md`) | Контракт расширяется аддитивно **57 → 59** (`doc_section`, `project_pr_impact`) |
| Дом `project_impact` | указан `src/graph/blast.rs` | **`src/graph/analytics.rs::analyze_impact`** (`blast.rs` — только edit-time `BlastHint`) | `Rationale` и агрегация PR-импакта идут в `src/graph/analytics.rs` |
| Томл-зависимость | не уточнена | **`toml = "0.9"` уже в `Cargo.toml:41`** | Ноль новых Cargo-зависимостей для `PprWeightsConfig` |
| Блок 5 (`parse_html`) | не реализован | **Незакоммиченный WIP в `src/project/ast.rs`** (`blank_html_comments` + `safe_byte_index`), без регрессионных тестов | Зафиксировать тестами (unit + e2e `project_scan`) и закрыть первым (T-79.1) |
| Инкрементальный AST-скан | общий риск затирания | **Подтверждено 3 бага в `src/project/mod.rs`**: DELETE по `file_path` без фильтра `provenance='SYNTAX'` (L718), `ON CONFLICT` затирает `provenance` (L755), `graph_edges` перетирает без ранга/`also_seen` (L841) | Все три закрываются в Фазе 80 (T-80.2) |
| File Size Cap | пробел на больших файлах | **18 языков имеют `max_bytes: NO_CAP`** (`ast.rs:250..1185`), `DEFAULT_CAP_BYTES = 2 MiB` | Единый `OB2H_AST_MAX_FILE_BYTES` (дефолт 2 MiB) в `scan_directory_with_cache` |
| YAML-ключ → `CALLS` | общий риск | `openapi.yaml`/`swagger.yaml` реально эмитят `node_type="Struct"` (`ast.rs:604`), попадая в `SYMBOL_TYPES` | В `resolve_calls` запретить таргетинг узлов из data/config-файлов (`.yml/.yaml/.json/.toml`) |
| `ts::map_python` shadowing | риск ложных `CALLS` | `map_python` вызывает regex `collect_call_sites_standalone` (`ast_backend.rs:796`) без скоупов | CST-фильтрация локально затенённых имён (`lambda`, вложенные `def`, параметры) |
| `graph_golden.jsonl` | 4 кейса | 4 кейса используются только в `tests/test_graph_golden.rs`, **не** входят в `ob2h bench all --json` | Расширить до 24 multi-hop кейсов и подключить секцию `graph_golden` в `bench all` |
| `skills/*` валидация | 20 скиллов | Из 20 скиллов большинство — компактные RU-адаптеры харнессов без 6 EN-секций `skill-lint.js` | Двухпрофильный CI: Tier-1 frontmatter + Tier-2 cosine `< 0.75` для всех; 6 секций строго для guardrail/engineering-скиллов |

## 2. Проблема и решение

После выхода `v2.0.1` ядро `ob2h` (Tree-sitter ×6 языков, U-PPR, Elbow Cutoff, BQ, `CO_CHANGES_WITH`, `TESTED_BY`, `Ralph Knowledge Layer`) закрывает ~80% возможностей внешних инструментов. Остаются **5 хирургических пробелов + 1 P0-дефект**:

1. **Фаза 79 (Волна P0 · Bugfix + Quick Wins):** закрыть регрессионными тестами падение `project_scan` на HTML/Blade с кириллическими комментариями (P0-6); внедрить guardrail-скилл `ob2h-mcp-v2-guard` (под 59 тулзов) и подключить CI-валидацию скиллов (Tier-1 + Tier-2 collision check `< 0.75`).
2. **Фаза 80 (Волна P1 · Обогащение AST и фиксы резолвера, S5):** извлечение `Rationale`-узлов (`// WHY:`, `# WHY:`, `// SAFETY:`, `// INVARIANT:`, `ADR-\d+` → `EXPLAINS`), интеграция `Rationale` в `analyze_impact` и `ralph_context`; collision-preserving `also_seen` (M14 `graph_edges.meta`) + Same-ID Semantic Shrink Guard в `ProjectService`; фиксы YAML-data guard, Python lexical shadowing и единого `OB2H_AST_MAX_FILE_BYTES`.
3. **Фаза 81 (Волна P1/P2 · Аддитивные MCP-инструменты и Mermaid, S5):** `doc_section(path, heading)` на лету с confinement и `redact_for_capture`; `project_pr_impact(id, base_ref, head_ref, min_confidence, format)` поверх `git diff` + `analyze_impact` + `TESTED_BY` + забытые `CO_CHANGES_WITH` + `Rationale`; опциональный `format=mermaid` в `project_call_path` и `project_pr_impact`.
4. **Фаза 82 (Волна P0/P2 · Bench Gate, Multi-Hop Golden и U-PPR Config, S2):** расширение `tests/fixtures/graph_golden.jsonl` до 24 multi-hop кейсов (2..3-hop по `CALLS`/`IMPLEMENTS`/`CO_CHANGES_WITH`/`QUERIES_TABLE`/`EXPLAINS`), включение `graph_golden` + `composite_score` в `ob2h bench all --json`, `OB2H_BENCH_GATE` on-by-default при наличии `golden.jsonl` + retry `15 → 8` на таймауте; `PprWeightsConfig` (TOML/JSON через `OB2H_PPR_WEIGHTS_FILE`) для ночного `Ralph Optimize`.
5. **Фаза 83 (Волна P1/P2 · Ralph Layer, Timeline, Post-Compaction и Graph-First Guard, S1/S2/S5/S6):** 1-строчный `<critical_invariants>` в `ralph_context(mode="lite")`, `findings[].kind = "doubt_review"` при сохранении ADR-K4; epoch-ms курсор `after_ms` в `memory_timeline`; clean-room детерминированный `post_compact=true` в `memory_context`; PreToolUse Graph-First Guard в плагинах (`plugins/ob2h/`, `plugin/dsh-ob2h/`, `plugin/ob2h/`).

## 3. Оценка Blast Radius (по AST `project_impact`)

| Модуль | Риск | Зависимости / co-change | Обязательная защита |
|---|---|---|---|
| `src/project/ast.rs`, `src/project/ast_backend.rs` | 🔴 HIGH | God Nodes; `src/cli/reindex.rs`, `src/cli/bench.rs`, `src/graph/{callpath,service}.rs` | Бамп `AST_EXTRACTOR_VERSION` 46→47, golden F1-гейты (`cargo test --features treesitter`) |
| `src/graph/pagerank.rs` | 🔴 HIGH | `src/memory/service.rs`, `src/cli/bench.rs`, `src/graph/telemetry.rs` | Дефолты `PprWeightsConfig` побитово эквивалентны текущим константам |
| `src/dream/bench_gate.rs` | 🔴 HIGH | `src/dream/conflicts.rs`, `src/cli/bench.rs` | Контракт `timeout ≠ rollback` сохранён; env-изоляция в тестах |
| `src/lifecycle/timeline.rs` | 🔴 HIGH | `src/viewer/data.rs`, `src/viewer/tabs/*.rs` | Строго аддитивное API (`after_ms`), сигнатура `load_entries_from_dir` не меняется |
| `src/graph/analytics.rs`, `src/ralph/mod.rs` | 🟢 LOW | Изолированные потребители | Обновление контракт-тестов `test_ralph.rs` и `test_graph_analytics_impact.rs` |

## 4. Лицензионная и архитектурная дисциплина

- **ADR-1…ADR-8, ADR-24…ADR-29 не нарушаются:** SQLite-only, ноль новых тяжёлых зависимостей, zero-dep default-сборка без `treesitter`/`onnx`.
- **ELv2 (`vendor/context-mode`):** строго **clean-room** реализация алгоритмов (`after_ms`, `post_compact` budgeted greedy selection) — ни одной скопированной строки кода из `vendor/context-mode/src/`.
- **MIT (`agent-skills`, `autoresearch`) / Apache-2.0 (`graphify`, `gemini-skills`):** при переносе скриптов `validate-skills.js` / `run-evals.js` и скиллов сохраняется attribution/LICENSE.

## 5. Не-цели

- Не разворачивать `graphify` как второй граф-сервер рядом с `ob2h`.
- Не менять `auto_verdict` (ADR-K4): `doubt_review` остаётся advisory finding'ом, вердикт итерации определяется только объективным `tests_summary`.
- Не трогать живой конфиг Hermes (`C:\Users\ipres\AppData\Local\hermes\config.yaml`) и не вносить правки в `C:\Projects\Omnes-agent` / `C:\Projects\omnes-aibot` (их спеки живут в своих репозиториях).
- Не переписывать 20 существующих харнесс-скиллов `skills/*` под 6 английских секций ради прохождения линтера — вместо этого линтер различает профили `harness` и `engineering`.
