# Changelog

Формат: Keep a Changelog (упрощённый). Версии — по мере появления пользовательского
контракта (MCP-инструментов).

## [2.0.5] - 2026-12-12

### Added
- **Фаза 79 (P0, `omnes-improvements`)**: guardrail-скилл `skills/ob2h-mcp-v2-guard/` (+ `references/migration.md`, контракт 59 инструментов); CI-валидатор скиллов `scripts/skills-ci/` (двухпрофильная проверка `harness`/`engineering`, Unicode-триггеры RU/EN, Tier-2 collision `< 0.75`) и джоба `skills-ci` в `.github/workflows/ci.yml`.
- **Фаза 80 (P1, S5)**: миграция БД **M14** (`SCHEMA_VERSION = 14`: nullable `graph_edges.meta TEXT` и `graph_nodes.meta TEXT`); `Rationale`-узлы (`// WHY:`, `# WHY:`, `// SAFETY:`, `// INVARIANT:`, `ADR-\d+` → `EXPLAINS`, в `project_impact`, не входят в `SYMBOL_TYPES`/`USAGE_EDGE_LABELS`); collision-preserving `also_seen` при слиянии рёбер (`SYNTAX > RESOLVED > HEURISTIC > GIT_HISTORY`) и Same-ID Semantic Shrink Guard (`:ast` при коллизии, откат при потере семантических узлов без `force`); фиксы резолвера (YAML/JSON/TOML data-config guard в `resolve_calls`, Python lexical shadowing в `ts::walk_python`, единый `OB2H_AST_MAX_FILE_BYTES` с дефолтом 2 МБ, `AST_EXTRACTOR_VERSION` 46→47).
- **Фаза 81 (P1/P2, S5) — контракт MCP 57 → 59 инструментов** (строго аддитивно, оба `readOnlyHint: true`):
  - **`doc_section(path, heading, id?)`** (#58): живое чтение секции Markdown с диска (YAML frontmatter, CommonMark code fences ```` ``` ````/`~~~`, path confinement, `redact_for_capture` с поддержкой backtick/quote-обёрток, подсказка доступных заголовков при промахе).
  - **`project_pr_impact(id?, base_ref, head_ref?, min_confidence?, format?)`** (#59): единый PR blast-radius по `git diff` с валидацией git-ref, агрегацией `analyze_impact`, `TESTED_BY`, двунаправленным поиском забытых `CO_CHANGES_WITH` (вне diff), `Rationale`-обоснованиями и Mermaid `flowchart LR`.
  - **`project_call_path(..., format?)`**: опциональный `format = "mermaid"` (`flowchart LR`); дефолт `markdown` сохранён байт-в-байт.
- **Фаза 82 (P0/P2, S2 — `Ralph Optimize` + `bench_gate` + `U-PPR`)**:
  - `tests/fixtures/graph_golden.jsonl` расширен с 4 до **24 multi-hop кейсов** (1–3 хопа по `CALLS`, `IMPLEMENTS`, `CO_CHANGES_WITH`, `QUERIES_TABLE`, `EXPLAINS`/`Rationale`, шум-хаб и `SUPERSEDED`-ловушка); вынесен общий `seed_graph_golden_fixture` + `eval_graph_golden` (`multi_hop_recall@10 = 1.0`, `superseded_leaked = 0`, `p95_ms < 50`); `MAX_HOPS` в `ppr_search` увеличен `2 → 3`, `CO_CHANGES_WITH`/`EXPLAINS` стали двунаправленными в PPR, добавлен `.git`-guard в `git_dirty_files` (срезал ~300 мс/запрос на Windows).
  - `ob2h bench --mode all --json` включает секции `graph_golden` и `optimize` (`composite_score = 0.5*recall@5 + 0.3*mrr + 0.2*multi_hop_recall@10`, `floor_guard_ok`).
  - `OB2H_BENCH_GATE` включён по умолчанию при наличии `data_dir/bench/golden.jsonl` (`OB2H_BENCH_GATE=0` — kill-switch); при таймауте на `QUICK_CASES=15` выполняется 1 автоматический ретрай на `QUICK_CASES_RETRY=8` (`retried: true`), сохраняя `timeout ≠ rollback`.
  - `PprWeightsConfig` (TOML/JSON через `OB2H_PPR_WEIGHTS_FILE`, без новых зависимостей) + пример `docs/ppr_weights.example.toml`.
- **Фаза 83 (P1/P2, S1/S2/S5/S6 — Ralph Layer, Timeline, Post-Compaction, Graph-First Guard)**:
  - **`ralph_context(mode="lite"|"full")`**: 1-строчный `<critical_invariants>` (≤ 240 симв.) из `Rationale`-узлов (`SAFETY`/`INVARIANT`/`ADR-*`) и `constraint`/`CARVE_OUT` findings; **`ralph_iteration`**: поддержан `findings[].kind = "doubt_review"` (ADR-K4 для `auto_verdict` не меняется).
  - **`memory_timeline`**: опциональный UTC epoch-ms курсор `after_ms` + `limit` (возврат `next_after_ms`, устойчивая пагинация при `pc ↔ vps` sync; старые `anchor`/`before`/`after` сохранены).
  - **`memory_context`**: опциональный детерминированный LLM-free режим `post_compact=true` (приоритеты `gotcha/error (900) > decision (500) > slot (400) > memory (200)`, recency decay, жадная упаковка целых строк без обрезки посередине + pointer-фолбэк `- [ptr] key=...`).
  - **PreToolUse Graph-First Guard** (fail-open, окно 30 мин, кап `OB2H_GUARD_NUDGE_CAP=5`, сброс на `compact`/`on_pre_compress`, опциональный `OB2H_GUARD_STRICT=1`, пропуск внешних файлов и устаревшего графа): `plugins/ob2h/hooks/{hooks.json,graph_first_guard.mjs}`, `plugin/dsh-ob2h/lib/guard.js`, `plugin/ob2h/__init__.py`.
- **Плагин для маркетплейсов ZCode и Claude Code** (`plugins/ob2h/`, каталог `ob2h-plugins` в `.claude-plugin/marketplace.json`): MCP-сервер `ob2h` (59 инструментов) + скиллы `ob2h` и `ob2h-setup`; настройки `ob2h executable` и обязательная `Data directory` (`OB2H_DATA_DIR`); README на английском и китайском.
- **DSH: пакет `dsh-ob2h` как bundle + маркет-индекс** (`index.json` в корне репозитория, формат plugin market index 1): объявление `dsh.bundle`, `engines.dsh` (`^0.2.0-rc.2`), локали en/zh/ru (заголовок, описание, документ-превью), иконка; генератор индекса `scripts/make_dsh_index.py` (версия закрепляется за коммитом пакета, источник — Git, npm не используется).

### Changed
- **DSH-плагин `plugin/dsh-ob2h`**: манифест стал публикуемым (`private` снят, описание на английском, экспорт патча и локалей); bundle-патч вставляет строки `mcp-ob2h` и `ob2h-memory` **выключенными** — у ob2h нет пользовательского каталога по умолчанию, их настраивают до включения (в Фазе 83 добавлен опциональный `lib/guard.js`). Локальная установка `ob2h agent install --agent dsh` работает как раньше.

## [2.0.1] - 2026-11-16

### Added
- **Ф78 (заказ владельца)**: дрим читает daily-логы напрямую (`dream_status`/`dream_log` в stats — опциональное поле `daily`: сколько записей потреблено из daily помимо history.jsonl); `Workspace.read_daily_from_offsets` + курсор `.daily_dream_cursor`; daily-оффсеты двигаются только при успехе прогона.
- **Issue #2.3 — ETA прогрева эмбеддера**: degraded-ответ `memory_search` при `warming_up_embeddings` дополнен оценкой `warming_seconds_left` (скользящее среднее последних 10 прогревов, kv `metrics.embedder_warm_*`); без истории — `warming_seconds_elapsed` с пометкой «первый прогрев».
- **Issue #3 / Фаза 78 — AST-поддержка ассемблера**: записи `asm-gas` (`.s`/`.S`) и `asm-intel` (`.asm`) в реестре `LANGS`; диалекты GAS AT&T/GAS Intel/NASM/MASM — сниффингом контента (`asm_dialect`); узлы `Function` (метки кода, MASM `PROC/ENDP`), `Macro`, `Data` (`.equ`/`EQU`/`%define`, data-метки); `IMPORTS` (include-директивы), entry-пометки (`.globl`/`global`/`PUBLIC`); skip-листы `ASM_LABEL_SKIP`/`ASM_REG_SKIP` (`.L*`, `@@`, `__x86.get_pc_thunk.*`, `*.cold/.plt/.got`, регистры x86-64/AArch64/RISC-V); косвенные вызовы и `@PLT`-суффиксы обрабатываются. **C/C++ получил сбор call_sites** + линкерный мост C → asm (bare-вызов в единственный asm-кандидат, `typepass:asm-bridge`) — кросс-языковые цепочки в `project_call_path`. Golden-эталоны `asm-gas/asm-nasm/asm-masm` (вшитые, 8 языков).
- **Issue #3 / Фаза 78b — tree-sitter для GAS**: грамматика `tree-sitter-asm` 0.24 под фичей `treesitter`; `ts::map_asm` зеркалит node_id regex-пути (паритет-тест); включение только для GAS-диалекта (NASM/MASM — regex, generic-грамматик нет); LRU/ERROR-fallback/kill-switch `OB2H_TREESITTER=0` переиспользованы; F1-гейты 70.11/71.7 против эталона. Спайк CST kind'ов зафиксирован в design.md.
- **Issue #1 — PIN-диалог сейфа из MCP**: `secrets_set`/`secrets_get` при locked сейфе спавнят скрытый хелпер `ob2h secrets ask-pin` (тот же бинарник, окно eframe в отдельном процессе); PIN вводится локально в окне и по локальному pipe попадает в сервер (Argon2id+verifier, новый TTL) — через MCP/LLM/чат PIN не проходит (ADR-18). Гейты: gui-сборка + `OB2H_PIN_GUI!=0` (дефолт on); таймаут окна `OB2H_PIN_TIMEOUT_SECS` (дефолт 60); Cancelled → `[Error] ввод PIN отменён пользователем` без ретраев; headless/без-gui — контракт v2.0.0 с подсказкой про CLI. Поток UX: docs/HERMES_INTEGRATION (аддендум v2.0.1).

### Changed
- **Issue #2.4 — CLI backup**: добавлены подкоманды `ob2h backup create [--scope full|quick]` и `ob2h backup verify <path>` (хелп и доки согласованы); старые флаговые формы `ob2h backup --scope ...` / `--verify <path>` сохранены.

### Fixed
- **Issue #2.1 — CLI secrets без TTY**: `secrets unlock/init/rekey/list/show` при stdin ≠ TTY больше не зависают на `rpassword` — сразу контрактная ошибка `[Error] PIN-запрос требует интерактивный терминал или GUI-сборку [Подсказка: …]` (живой тест v2.0.0: `ob2h secrets unlock </dev/null` не завершался >2 мин).
- **Issue #2.2 — `memory_feedback` без key**: контрактная ошибка с подсказкой, где взять key (поле `key` результата `memory_search`/`memory_save`), и что id уроков (`lsn_*`) не подходит.
- **ask_json** (`memory_feedback`/`knowledge_reconcile`/дрим-фазы 2/ревизии): LLM-ответ с пояснительным хвостом после JSON («Note: …») больше не валит парсинг — `clean_json_markdown` вырезает первое сбалансированное JSON-значение (симптом: дрим run 104 — запись съедена, edits=0).
- **Ralph (75.1)**: `attach_git_head_sha` сохраняет исходную meta finding'а при отсутствии git-корня/ша (ранний `?` терял `ceiling`/`no_trigger` и ломал debt-леджер в `ralph_report`).

## [2.0.0] - 2026-11-15

### Added
- **Фаза 72 & 72b — Vector Spaces, Multi-Model & Binary Quantization**: таблица `vector_spaces`, `EmbeddingFingerprint` (модель+dim+чанкер), пакетная переиндексация `ob2h reindex --embeddings`, BLAKE3 `file_blobs` кэш, `src/vector/bq.rs` (бинарное квантование + Hamming/Popcnt), опциональная фича `onnx` (`fastembed`).
- **Фаза 73 — U-PPR, AST-скелет и наблюдаемость WAL**: Usage-Weighted PageRank (`U-PPR`) с анти-голоданием, `subtokens` в FTS5, `max_tokens` + Elbow cutoff в `graph_reason`/`memory_context`, `wal_checkpoint` трассировка.
- **Фаза 74 — Автономное разрешение конфликтов Dream (`knowledge_reconcile`)**: трёхуровневая классификация конфликтов, предфильтрация (category + Entity Overlap + `cosine > 0.82`), offline/online детектор противоречий, рёбра `SUPERSEDES`/`CONTRADICTS`, `git_head_sha` привязка, `DreamBudget`, автооткат по метрикам bench (ADR-13), новый MCP-инструмент `knowledge_reconcile` (`apply=false`/`true`).
- **Фаза 75 — Интеграция Ralph и Sync v2**: `git_head_sha` валидация свежести findings, `tracing` spans (`embed`, `parse`, `vec`, `fts`, `ppr`, `dream`, `wal_checkpoint`) в `omnes_stats`, синк `SUPERSEDES`/`CONTRADICTS` + CRDT `max` для `access_count`.
- **Фаза 76 — Кроссплатформенный Lifecycle**: `src/cli/lifecycle.rs`, `dist-workspace.toml` (`cargo-dist`), `packaging/ob2h.iss`, `ob2h doctor --fix` (preflight + аварийная очистка), JSONC-safe патч IDE, user-space демоны (`ob2h service install/uninstall`), `ob2h completions`, `ob2h models hydrate`, `ob2h self uninstall [--keep-data | --purge-data] [--silent]`.
- **Фаза 77 — CI/CD, миграции и документация**: матрица `.github/workflows/release.yml` (включая `x86_64-unknown-linux-musl`, `SHA256SUMS-*.txt`, SBOM, optional secret-gated signing), `ob2h migrate --dry-run`, ADR-24..29, `docs/INSTALL.md`.

### Changed
- **73.6 (`memory_feedback`)**: добавлен опциональный параметр `node_id` для Mute Node (`trust_score *= 0.3` на `graph_nodes`); при передаче `node_id` поле `key` необязательно.
- **73.8 (`graph_reason`, `memory_context`)**: добавлен параметр `max_tokens` в `graph_reason` (и поддержка `max_tokens >= 256` с `project_id` в `memory_context`) для выдачи токен-бюджетного AST-скелета U-PPR с отсечением мусорного хвоста (Elbow/Drop-off Cutoff).

### Fixed
- **CI (77.1)**: musl-таргет релизной матрицы (`x86_64-unknown-linux-musl`) падал дважды: (1) `aws-lc-sys`/bundled sqlite не находили C-компилятор — добавлены `musl-tools`/`musl-dev` и env `CC/AR` (`musl-gcc`); (2) `sqlite-vec 0.1.9` использует BSD-типы `u_int8_t`, отсутствующие в musl — добавлены CFLAGS-макросы `-Du_intN_t=uintN_t` для musl-джобы.

## [1.9.11] - 2026-11-15

### Added
- **Фаза 70 — гибридный AST-движок Tree-sitter (остаток, 70.7–70.15)**: декларативные
  .scm-запросы символов 5 языков с кросс-проверкой mapper'ов; инкрементальный парсинг
  (LRU-64 деревьев + `Tree::edit` по префикс/суффикс-диффу); fallback на regex при
  доле ERROR-узлов > 10%; fuzz proptest (384 случая без паник); канонический
  SCIP-подобный дескриптор `scip_descriptor`; Generated File Stubbing (`*.g.dart`,
  `*.freezed.dart`, `*.pb.dart`, `*.pb.rs`, `*.generated.ts` — только публичные
  сигнатуры, ноль CALLS/ROUTE). Фича `treesitter` — опциональная, бюджет грамматик
  5.66 МБ ≤ 8 МБ. AST_EXTRACTOR_VERSION 45→46 — первый скан после апгрейда
  автоматически становится полным ресканом проекта.
- **Фаза 71 — глубокий call graph и межфайловые связи**:
  - **71.1–71.2** — CST-извлечение вызовов в 5 walker'ах (цепочки `a.b().c()` по
    звеньям), тестовые узлы (`kind_detail='test'`, детект 5 языков) и рёбра
    `IMPLEMENTS` (rust impl / ts implements / dart);
  - **71.3** — миграция схемы v11→v12: словарь provenance v2.0 (SYNTAX/HEURISTIC),
    `graph_nodes.kind_detail`/`subtokens`/`bq_mask`, `file_blobs` (72b.5),
    sub-токеновая FTS5-декомпозиция имён;
  - **71.4** — file-scope таблица импортов: резолв квалифицированных вызовов
    (`helpers::run()`, `mod.fn()`, `pkg.Func()`) по импортам файла, статика
    `Type::method()` по same-file типу, go-пакеты по каталогу, ImportRef для
    TS (named/namespace/default) и методы классов в regex-TS;
  - **71.5** — SFC Vue/Svelte: гибридный разбор (`treesitter:sfc`) — regex-мосты
    Ф48.3 + tree-sitter разбор `<script>`-блоков через TS-грамматику;
  - **71.7** — F1-гейты качества на исчерпывающих golden-эталонах: symbol F1 ≥ 0.95
    (все 5 языков), call F1 ≥ 0.90 — достигнуто 1.0; метрики в `ob2h bench`;
  - **71.8** — co-change граф (Temporal Coupling): `git log --name-only` за 200
    коммитов, пары файлов с ≥3 совместными изменениями в компактных коммитах
    (≤10 файлов) получают ребро `CO_CHANGES_WITH` (GIT_HISTORY) между file-узлами —
    межъязыковые связи, которых не видит AST (хендлер ↔ SQL-миграция ↔ API-клиент);
    идемпотентная достройка при каждом скане.

### Changed
- **project_impact (71.6): новый опциональный аргумент `min_confidence`** (number,
  0.0–1.0, дефолт 0.5) — фильтр рёбер при обходе обратных зависимостей. Дефолт
  включает эвристические рёбра виртуальных вызовов (71.4) и co-change связи
  `CO_CHANGES_WITH` (71.8, GIT_HISTORY, confidence 0.5–1.0 по частоте
  совстречаемости); 0.7+ — только точные RESOLVED/SYNTAX. В ответ добавлен
  блок «🧪 Затронутые тесты (TESTED_BY)» — тестовые узлы (kind_detail='test')
  среди затронутых; агент сразу видит, что прогонять после правки функции.
- Документация переведена на бренд семейства Omnes (OmnesProducts): логотип
  «слон в угольном круге + оранжевый промпт», палитра Dark Charcoal `#111827` /
  Off-White `#F4F5F7` / Brand Orange `#FF6B00`.

## [1.9.10] - 2026-11-14

### Changed
- **Viewer: ребрендинг по брендбуку семейства Omnes** (OmnesProducts): палитра
  charcoal `#111827` / off-white `#F4F5F7` / сигнальный orange `#FF6B00` (тёмная тема),
  светлая тема на off-white с контрастным акцентом `#C24E00`; логотип ob2h (слон в
  угольном круге + оранжевый промпт `>_`) в шапке и иконке окна/taskbar; шрифты
  Segoe UI (текст), Segoe UI Bold (заголовки), Consolas (код), Segoe UI Symbol
  (моно-глифы) — читаются из системных Windows, без них дефолты egui. Плоские
  карточки, пилюли-табы с акцентным индикатором, без градиентов.
- **Viewer: UX-полировка всех табов**: хоткеи Ctrl+1…6 (табы), Ctrl+F (фокус поиска),
  Esc (сброс выбора), F5 (обновление); статус-бар (соединение read-only, путь БД,
  время обновления); счётчики записей и кнопка очистки поиска ✕; пустые состояния
  с подсказкой «что делать» во всех табах; память — master-detail при ширине ≥900 px
  и стабильный выбор по id (не сбрасывается авто-обновлением 2 с); граф — зум-тулбар
  +/−/сброс, легенда топ-8 типов, двойной клик центрирует узел; уроки — поиск по
  контенту/контексту/тегам; слоты — развернуть/свернуть длинных; сессии — бейджи
  ролей и человекочитаемые метки времени; секреты — autofocus PIN, баннеры
  успеха/ошибки, предупреждение при TTL < 60 с, деструктивная кнопка удаления.
- **Viewer: правки по итогам живого UI-аудита**: заголовки карточек памяти, слотов,
  секретов и узлов графа — явный цвет текста для `.strong()` (egui берёт strong-цвет
  из активной заливки кнопок, из-за чего в светлой теме заголовки были невидимы);
  реплики сессий переносятся по словам, а не режутся краем окна; граф — подписи
  хабов (топ-24 по степени) видны всегда, остальные при зуме ≥ 1.5 либо
  наведении/выборе, кольцо наведения, холст выше без выбранного узла; пустые
  состояния в оптическом центре; статистика — плитки равных колонок; дефолт окна
  1000×640 pt (влезает в 1080p при 125–150% DPI); цвета типов кодового графа —
  PascalCase AST-типы (File/Function/ExternalModule/…) больше не падают в серый
  дефолт, легенда и холст раскрашены по типам.
- **Viewer: граф разбит по темам** — комбо срезов в тулбаре: «Общая память»
  (граф знаний без project_id, дефолт), каждый проект отдельно (список по убыванию
  размера) и «Все темы»; степень узлов и хабы считаются внутри среза, рёбра не
  пересекают темы; смена среза сбрасывает выбор/панораму/зум. Запросы срезов —
  JOIN по индексам, перезагрузка графа раз в 10 с, список проектов кэшируется
  на минуту: UI не подвисает на корпусе ~860 тыс. узлов.

### Notes
- MCP-контракт не менялся (56 инструментов); изменения только визуальные.
- Новая gui-зависимость `image 0.25` (png-only, optional) — уже транзитивная через
  eframe; запись в PLAN.md §6.

## [1.9.9] - 2026-11-14 (план: PLAN_v1.9.9.md)

### Added
- **Уроки (lessons, Фаза 64):** процедурный опыт «что делать / чего избегать / когда
  применимо» с показателем уверенности. Дедуп по fingerprint контента — повторное
  сохранение того же текста **укрепляет** существующий урок (`conf' = conf +
  0.1·(1−conf)`, мержатся source_ids, кап 50), дубль не создаётся. Recall =
  FTS5-trigram × confidence × recency-буст, фильтры проект/min_confidence,
  детерминированный тай-брейк. Недельный decay-sweep в дриме (курсор kv
  `lessons_decay_last_ts`, пол 0.05) — **без автоудалений** (ADR-11): conf ≤ 0.10
  при reinforcements == 0 → кандидат на забывание в отчёте; удаление — tombstone
  по явной команде. Миграция M11 (schema v10→11): таблицы `lessons` + `lessons_fts`
  (external content, триггеры как в M10), `slots` (под Ф65), `audit_log`.
- 4 новых MCP-инструмента (**контракт 41 → 45**): `lesson_save`, `lesson_recall`,
  `lesson_list`, `lesson_delete`; аннотации: lesson_recall/lesson_list readOnlyHint,
  lesson_delete destructiveHint.
- **Слоты рабочего контекста (slots, Фаза 65):** редактируемые агентом budgeted-единицы
  памяти (pinned, size_limit 1..20000, scope project/global; project-слот затеняет global).
  6 новых MCP-инструментов (**контракт 45 → 51**): `slot_list/get/create/append/replace/delete`
  (append при переполнении — 413-семантика с текущим размером и подсказкой; операции в
  audit_log; read_only-слоты защищены). **Инъекция в контекст**: `memory_context` и ресурс
  `memory://context` добавляют блок `<agent_slots>` после памяти — pinned+непустые, по
  алфавиту, бюджет `OB2H_SLOTS_MAX_CHARS` (дефолт 1500), усечение по границе целого слота,
  блок отдаётся и при пустой памяти. Seed-дефолты §5.3 (pending_items, session_guidance,
  project_context, user_rules, self_notes) создаются лениво при slot_list. Слоты не
  индексируются векторно (контекст, а не факты). **Синк**: lessons/slots в дельта-бандлы
  (LWW по updated_at/origin; счётчик reinforcements у уроков монотонный — max сторон;
  no-op-гвард импорта сравнивает значимые поля — фикс «проглатывания» reinforce в ту же
  секунду), counts/checksums в `sync local-stats` и `sync verify`; audit_log и secrets
  по-прежнему вне бандлов. M11 дополнен колонкой `origin` в lessons/slots (схема v11
  ещё не в релизе — правка на месте).

- **Хронология и рекап сессий (Фаза 66):** 2 новых MCP-инструмента (**контракт 51 → 53**):
  - `memory_timeline` — окно записей daily-логов вокруг якоря (ISO-дата либо
    подстрока из диалога; `before`/`after` до 50; без якоря — хвост); read-only,
    аннотация readOnlyHint.
  - `session_recap` — дайджест сессии через LLM с **инкрементальным курсором
    префикса** (kv `recap:<sid>` = {prefix, digest}): повторный вызов на неизменённой
    сессии — кэш-хит **без LLM-вызова**, растущая сессия до-суммаризуется по хвосту;
    extractive-фолбэк при недоступном LLM (детерминированный); `save=true` → факт
    в `memories` (category/source=recap, `meta.source_ids` — ссылки
    `daily/….jsonl#L…` для провенанса Ф67).
  - Ф66.4: dream-слот-рефлекс — порт slot-reflect agentmemory: свежие TODO
    daily-логов текущего дня → global `pending_items` (append недостающих, cap 20),
    счётчики дня → global `session_guidance`; за флагом **`OB2H_DREAM_SLOTS`**
    (дефолт off), вызывается в autodream-регламенте после decay-sweep. Global-скоуп
    — у дрима нет проектного контекста (записано в PLAN.md §6).

- **Провенанс фактов (Фаза 67):** 1 новый MCP-инструмент (**контракт 53 → 54**):
  `memory_verify(memory_id)` — трассировка от записи памяти к исходным наблюдениям
  daily-логов с цитатами (timestamp/author/session/фрагменты) и счётчиком. Порядок
  цепочки: `meta.source_ids` (точные ссылки `daily/….jsonl#L…` от recap/lessons) →
  `meta.session_id` (скан сессии; строки без вхождения id отсеиваются до
  serde-парса — 13.9 мс на worst-case корпусе 5002 пары, цель <50 мс перекрыта).
  Tombstone-записи верифицируются наравне с живыми; отсутствие метаданных — честный
  `provenance: none`, не ошибка. Аннотация readOnlyHint.

- **Аудит-леджер (Фаза 68):** 1 новый MCP-инструмент (**контракт 54 → 55**):
  `memory_audit(operation?, limit=50)` — просмотр append-only журнала операций
  (actor/action/targets/details, аннотация readOnlyHint); CLI `ob2h audit [--action …]`.
  Инструментированы: `memory_forget` (**новый опциональный аргумент `reason`** —
  governance-семантика, контракт аддитивен), `memory_feedback`, `memory_merge`,
  `slot_*`/`lesson_*` (с Ф64/65), `workspace_write` (имя файла и размер, контент — нет),
  `secrets_set/get/delete` (**только имена** — значения секретов в леджер не пишутся
  никогда, ADR-21). Запись fail-open (ошибка аудита не валит операцию). Ретеншн:
  недельная ротация в autodream — записи старше 90 дней вычищаются (курсор kv
  `audit_prune_last_ts`); в бандлы синка audit_log не входит (как и раньше).

- **Скрабинг секретов и bench-метрики полноты (Фаза 69):**
  - **Скрабинг в конвейерах захвата** (`src/lifecycle/redact.rs`, без regex-крейта):
    перед записью в daily-логи (`session_log`/`session_ingest` — а значит, и во все
    LLM-конвейеры, читающие логи) текст маскируется по паттернам `sk-…` (≥16),
    `ghp_/gho_/ghs_/ghu_…` (≥20), `Bearer <token>`, URL-userinfo
    (`scheme://user:pass@` → `scheme://[REDACTED]@`), присваиваниям
    `KEY=/TOKEN=/SECRET=/PASSWORD=/OB2H_*=…` и **именам записей Secrets Vault**
    (`api.key=значение` → `api.key=[REDACTED:vault]`; имя известно без unlock,
    значения зашифрованы). Разделители (новые строки/двойные пробелы) сохраняются
    байт-в-байт — daily-логи остаются точным источником для хронологии/рекапа.
    Гейт `OB2H_REDACT=0`. Новых зависимостей нет.
  - **Bench-метрики полноты** (`ob2h bench`, LongMemEval-стиль): **recall-all@k**
    (доля кейсов, где ВСЕ ожидаемые ключи в топ-k) и **any-hit@k** (хотя бы один) —
    в search/context/code-режимах, выводе и `bench/history.jsonl`
    (`recall_all@5`/`any_hit@5`). Старый golden (один ключ) читается как раньше —
    для него recall-all совпадает с «найден/не найден». Порог гейта ADR-13 не
    меняется — новые метрики пока наблюдение.

- **Окно просмотра (Viewer, Фаза 70):** нативное окно (`eframe`/`egui`, feature `gui`)
  для владельца — табы **Память** (FTS-поиск, фильтры проект/категория/источник/min trust,
  детали с meta и memory_links), **Граф** (детерминированный force-layout, топ-узлы по
  степени с cap `OB2H_VIEWER_GRAPH_MAX_NODES=300`, pan/zoom, цвет ребра по типу, клик →
  детали), **Сессии** (реплей daily-логов: ходы user/assistant, поиск — аналог agentmemory),
  **Уроки/Слоты** (tombstones скрыты, заглушка «нет данных»), **Статистика** (счётчики,
  размер БД, schema_version, топ категорий/проектов, имена секретов без значений).
  Правила: БД открывается **read-only** (`SQLITE_OPEN_READ_ONLY` + `PRAGMA query_only`,
  фолбэк RW+query_only если WAL без -shm не читается) — «ни одной записи» (интеграционный
  тест сравнивает байты БД+WAL до/после полной сессии просмотра); миграции не запускаются,
  каталоги не создаются. Single-instance: lockfile `data/viewer.lock` (pid + проверка
  живости, брошенный lock мёртвого процесса перехватывается). Авто-обновление 2 с + F5,
  RU/EN (`OB2H_UI_LANG`/sys-locale, подход ADR-23), тёмная/светлая тема в стилистике
  omnes agent (тёмный фон, красный акцент, карточки). Ядро (data/lock/layout/texts/theme)
  headless-тестируемо; окно — тонкая оболочка. CLI: `ob2h viewer [--data-dir …]`
  (перехватывается до init_app — не пишет в БД даже при старте).

- **Секреты во viewer (Фаза 71):** вкладка «Секреты» — конечный автомат
  not_initialized / locked / unlocked поверх переиспользуемого `SecretsService`
  (владеет им процесс viewer, своё соединение — unlock во viewer не влияет на serve).
  «Начать сохранять» → init (PIN дважды со сверкой; повторный init запрещён с подсказкой);
  locked → поле PIN (4 цифры, Enter); unlocked → TTL-индикатор и «Заблокировать».
  Операции: добавление (валидация имени как secrets_set), reveal (маска ••••, авто-скрытие
  15 с), копирование в буфер (с предупреждением), удаление с подтверждением. Каждая
  операция — в audit_log (`actor=user`, `source_tool=viewer`, только имена/размеры —
  значения никогда). Неудачный PIN не пишет в БД; ключ zeroize при lock/TTL/закрытии окна
  (Drop + явный shutdown). Headless-сборка отвечает честным `[Error] … [Подсказка]`.

- **Активация viewer (Фаза 72):** 1 новый MCP-инструмент (**контракт 55 → 56**):
  `viewer_open` — detached-спавн `current_exe() viewer --data-dir …` (Windows:
  `CREATE_BREAKAWAY_FROM_JOB | DETACHED_PROCESS` с фолбэком без breakaway, если job
  запрещает; Unix: `process_group(0)`); статусы `opened` / `already_running` /
  `gui_unavailable` (без feature gui — честная ошибка с подсказкой, не паника).
  `ob2h doctor` — строка «Viewer: доступен / сборка без gui». Контракт-тест плагина
  обновлён до 56 инструментов. Новые target-зависимости только для проверки живости pid:
  `windows-sys` (Win32) / `libc` (Unix) — уже были транзитивными в Cargo.lock.
  Скиллы ob2h/ob2h-zcode: питфоллы viewer_open/headless и «PIN в чате не запрашивать
  никогда»; доки README/HERMES_INTEGRATION/SYNC обновлены.

## [1.9.2] - 2026-11-03

### Added
- **Три эшелона снабжения LLM — ob2h больше не остаётся без модели:**
  1. Явный ключ `OB2H_LLM_*` (литерал или имя найденной env-переменной, фолбэк `<data_dir>/.env`).
  2. **Автоподхват основной LLM harness-системы** (`src/llm/harness.rs`): при MCP `initialize` по `clientInfo.name` ob2h читает конфиг подключённой системы и подменяет LLM-клиент (`SwappableLLM`): hermes → `%LOCALAPPDATA%/hermes/config.yaml` (активный provider: `api`/`base_url`, ключ `api_key`/`key_env`); zcode/omnesagent → `~/.omnesagent/config.toml` (deepseek/openrouter; anthropic-провайдер пропускается — другой протокол); codex → `~/.codex/auth.json` (API-key mode); claude/trae/qoder/dsh — account-auth → локальная модель. Форс: `OB2H_LLM_HARNESS=<имя>`; гейт: `OB2H_LLM_HARNESS_DETECT=0`.
  3. **Локальная мини-модель для дриминга** (`src/llm/local.rs`): `LocalMiniLLM` на Candle (Qwen3), дефолт `Qwen/Qwen3-0.6B`, автоскачивание ~1.4 GB через `hf-hub` при первом вызове (лениво, старт serve не блокирует). `OB2H_LOCAL_LLM=0` — выключить; `OB2H_LOCAL_LLM_MODEL` — другая qwen3-совместимая модель.
- Бамп `candle-core`/`candle-nn`/`candle-transformers` 0.8 → 0.9.x (поддержка архитектуры Qwen3; эмбеддинги совместимы без правок).
- `knowledge_extract` при неудачных LLM-вызовах явно сообщает `[Error] LLM-экстракция не удалась для N/M чанков: …` с подсказкой (чанки остаются проиндексированными); резолв `OB2H_LLM_API_KEY` надёжнее (имя переменной → окружение → `<data_dir>/.env` → `./.env`, громкий warn если имя нигде не найдено).

### Changed
- `make_llm` без явного ключа строит `LocalMiniLLM` вместо `OpenAIClient` с пустым ключом (молчаливые 401). CLI-процессы (`ob2h dream` без serve) harness-детект не получают — работают эшелоны 1/3.

## [1.9.0] - 2026-11-01

### Added
- **Безопасное хранилище секретов (Secrets Vault, v1.9, Фазы 56–59):**
  - Защищенный сейф с шифрованием XChaCha20-Poly1305 (AEAD) и мастер-ключом на базе Argon2id (m=64MiB, t=3). Мастер-ключ хранится исключительно в памяти (zeroize) и затирается по истечении TTL (дефолт 30 мин) или явной команде `lock`.
  - 5 новых MCP-инструментов (контракт 36 → 41): `secrets_status`, `secrets_set`, `secrets_get`, `secrets_delete`, `secrets_lock`.
  - Полная изоляция от конвейеров памяти, RAG-поиска, графа, дрима и синхронизации (ADR-21, ADR-22). Секреты никогда не попадают в бандлы синхронизации и контекст LLM.
  - CLI подкоманды `ob2h secrets`: `init`, `unlock`, `lock`, `status`, `rekey`, `list`, `show <name>`.
  - Безопасный локальный IPC (loopback TCP) для передачи разблокировки из CLI в работающий сервер без записи ключа на диск.
  - Миграция схемы БД M9: таблица `secrets` + kv verifier/salt/kdf_params.
- **Графическое окно ввода PIN для хранилища секретов (ADR-23).** Компактное окно
  (380×240, без изменения размера, always-on-top) с четырьмя визуально разделёнными
  квадратными полями — по одной цифре в каждом; `Enter` подтверждает, `Esc` отменяет.
  Автоматически открывается при активации модуля обработки секретов (`ob2h secrets
  init/unlock/rekey/list/show`) вместо терминального `rpassword`. Двуязычный интерфейс
  (RU/EN) с автоопределением языка системы (`sys-locale`); `OB2H_UI_LANG=ru|en`
  форсирует язык. Окно — локальная часть процесса `ob2h` и не зависит от харнесса
  (Trae, Hermes, DSH, Claude Code, ZCode, Qoder, Antigravity…) — PIN по-прежнему
  никогда не проходит через MCP/LLM/чат (ADR-18). Новый PIN запрашивается дважды с
  сверкой. Если графическая подсистема недоступна (headless/SSH/CI), окно недоступно
  без аварийного завершения — ввод откатывается на терминал; `OB2H_PIN_GUI=0`
  отключает окно принудительно. Собирается только с feature `gui` (`cargo build
  --features gui`) — в релизной матрице без флага eframe/X11/Wayland не тянутся.
- **Формат PIN-кода сужен до ровно 4 цифр** во всех каналах ввода (окно PIN и терминал;
  решение владельца, закрывает открытый вопрос формата). Проверка — при создании и смене
  кода (`ob2h secrets init`/`rekey`): `[Error] PIN-код должен состоять ровно из 4 цифр`.
  `unlock` формат намеренно не проверяет, чтобы сейф, созданный до сужения правил, можно
  было открыть и перевести на 4-значный пин через `rekey`.
- **cordis-плагин памяти для DSH: `plugin/dsh-ob2h`** — то, чего у харнесса нет из
  коробки: автоматический recall перед ходом и автоматический захват ходов (аналог
  Hermes-MemoryProvider, но штатными средствами DSH). Плагин слушает waterfall
  `agent/pre-step` и подмешивает релевантные воспоминания user-сообщением с
  `source.kind: 'ob2h'` (блок `<agent_memory>…</agent_memory>`, бюджет 2,5 с и 4000
  символов), по `session/event` собирает ход и на `turn/end` пишет пару через
  `session_ingest` (источник `dsh`, ходы сабагентов пропускаются), а также добавляет
  заметку о памяти секцией системного промпта (`order 10300`). Ноль внешних
  зависимостей (только `node:*`) и ноль `@deepseek-ai/*`-пиров — чтобы плагин
  загружался независимо от раскладки пакетов профиля и не отключался гейтом версий;
  любая ошибка памяти fail-open. Тесты: 22 в `plugin/dsh-ob2h/tests` (`node --test`,
  подставные cordis-ctx и `ob2h serve`), 2 из них — против живого `ob2h.exe` при
  `OB2H_LIVE=1`. Контракт MCP-инструментов не менялся.
- **Наблюдаемость плагина `dsh-ob2h`: файловый лог и трассировка решений.** В
  Desktop-режиме вывод харнесса на диск не попадает, поэтому у плагина появился
  собственный лог (`logFile`, установщик ставит `<dataDir>/logs/dsh-plugin.log`):
  INFO-строки по одному решению на ход — `pre-step: подмешан блок памяти (N симв.)`
  и `turn/end <session>: записан ход (user N симв., assistant M симв.)` с явными
  причинами пропуска (`нет состояния` / `пустой ход` / `сессия сабагента`), плюс
  необязательная полная трассировка каждого события (`logEvents: true`). Заодно
  исправлено: реплики человека, поданные посреди хода («руление»), теперь
  аккумулируются в одну запись хода, а не перезаписывают предыдущую.
- **`ob2h agent install --agent dsh` ставит и плагин**: в блок `ob2h` патча профиля
  добавляется вторая строка `insert` (`ob2h-memory`) с абсолютным путём к
  `plugin/dsh-ob2h/index.js` и конфигом (binary/cwd/dataDir/source/author/logFile); если
  исходник не найден — ставится только MCP-строка с явным предупреждением. Установщик
  также проверяет наличие ключа LLM и подсказывает про `<репозиторий>/.env`.
- **Ключ LLM для DSH больше не пробрасывается через `!!js` в патч.** ob2h читает его
  сам из `.env` в рабочем каталоге (`dotenvy`), а пустая переменная из `config.env`
  мешала этому (dotenvy не перезаписывает существующие переменные) — строка убрана.
- **Интеграция с DSH (DeepSeek Harness): `ob2h agent install --agent dsh`** — MCP-сервер
  ob2h подключается к харнессу штатным плагином `@deepseek-ai/dsh-mcp-client`:
  идемпотентный блок `insert` между маркерами `# >>> ob2h:begin` … `# <<< ob2h:end`
  в `$DSH_HOME/profiles/<профиль>/cordis.patch.yml` (чужие патчи и ручная запись с
  `serverName: ob2h` не трогаются) + скилл `ob2h` в `$DSH_HOME/skills/ob2h/SKILL.md`
  из нового исходника `skills/dsh/SKILL.md` (пути темплейтятся под машину). Инструменты
  видны модели как `mcp__ob2h__*`; профиль определяется по `$DSH_PROFILE`/`desktop`/`web`,
  дом — по `$DSH_HOME`/`~/.dsh`, `--path` задаёт профиль явно. Контракт MCP-инструментов
  не менялся. Гайд — `docs/DSH_INTEGRATION.md`, ADR-16 в `PLAN.md` §6.
- **`ob2h agent status` и `ob2h doctor` показывают DSH** — строка «DSH (DeepSeek Harness)»
  с путём patch-файла профиля; `doctor --fix` доустанавливает блок.
- **Команда `ob2h update` (check/apply/status)** с подкомандами:
  - `ob2h update check` — принудительная проверка GitHub Releases на новую версию
  - `ob2h update apply [--yes]` — скачать последний релиз, распаковать,
    self-replace бинарник, выполнить `plugin install` + `skill install`
  - `ob2h update status` — текущая версия, когда последняя проверка,
    какая версия доступна
- **Ежедневная проверка обновлений при старте `ob2h serve`**: если прошло >24ч
  с последней проверки (ключ `kv:update_last_check_ts`), автоматически опрашивается
  GitHub Releases; при наличии новой версии — уведомление в лог и stdout
  (обновление не применяется автоматически — только уведомление).
- **Env-параметры автообновления (OB2H_UPDATE_*)**: ENABLED (true/false),
  INTERVAL_HOURS (24), REPO (`presnyakov/ob2h`), CHANNEL (`stable` = latest release),
  CHECK_ON_START (true).

### Changed
- Новые зависимости: `self-replace 1` (самозамена exe), `semver 1` (сравнение версий),
  `zip 2` (распаковка релизных архивов, переиспользует существующий `flate2`).

## [1.7.0] — 2026-10-03

### Added
- **Безопасное хранилище секретов (Secrets Vault, v1.9, Фазы 56–59):**
  - Защищенный сейф с шифрованием XChaCha20-Poly1305 (AEAD) и мастер-ключом на базе Argon2id (m=64MiB, t=3). Мастер-ключ хранится исключительно в памяти (zeroize) и затирается по истечении TTL (дефолт 30 мин) или явной команде `lock`.
  - 5 новых MCP-инструментов (контракт 36 → 41): `secrets_status`, `secrets_set`, `secrets_get`, `secrets_delete`, `secrets_lock`.
  - Полная изоляция от конвейеров памяти, RAG-поиска, графа, дрима и синхронизации (ADR-21, ADR-22). Секреты никогда не попадают в бандлы синхронизации и контекст LLM.
  - CLI подкоманды `ob2h secrets`: `init`, `unlock`, `lock`, `status`, `rekey`, `list`, `show <name>`.
  - Безопасный локальный IPC (loopback TCP) для передачи разблокировки из CLI в работающий сервер без записи ключа на диск.
  - Миграция схемы БД M9: таблица `secrets` + kv verifier/salt/kdf_params.
- **AST-скан: новые форматы и языки (Ф47–Ф52 PLAN_v1.7)** — контракт MCP не менялся
  (36 инструментов), схема БД без миграций, все парсеры детерминированные (без LLM).
- **Ф47. Единый реестр `LangSpec`/`LANGS`** (ADR-AST-2): три дублирующих whitelist'а
  расширений (collect_files, watcher::is_code_file, диспетчер parse_file) сведены к
  одной таблице; единый `SKIP_DIRS` (+`vendor` для вотчера, `logs`/`backups` для
  обходчика); cap размера файла `max_bytes` (для текущих языков NO_CAP — поведение 1:1);
  `NODE_TYPE_BY_PREFIX` для авто-создаваемых целей рёбер (ADR-AST-6);
  `tests/test_ast_langs.rs` с инвариантом консистентности реестра. Словари
  node_type/edge_label задокументированы до полного перечня v1.7.
- **Ф48. Веб: HTML/CSS/SCSS/blade + SFC template/style.** `parse_html`: теги с `id` →
  `Element` (`el:`), `<script src>` → IMPORTS (file:/module:), `<link rel=stylesheet>` →
  STYLES (file:/css: Stylesheet), `class` → BINDS_CLASS (INFERRED, `cssclass:`),
  `form action`/`href`/`hx-*` → ROUTE (INFERRED, только in-app пути). `parse_css`:
  `.foo` → CssClass, `#bar` → CssId, `--var` → CssVar, `@import` → IMPORTS; дедуп
  классов по файлу. Laravel blade (`.blade.php`) идёт HTML-парсером через
  `Matcher::Predicate`. `parse_sfc` дополнен разбором `<template>` (BINDS_CLASS +
  PascalCase-компоненты → IMPORTS) и `<style>` (parse_css с line_offset).
- **Ф49. API-контракты: proto, GraphQL, OpenAPI (json+yaml) и мосты.** `parse_proto`
  (package/service/rpc/message/enum/import/USES_SCHEMA), `parse_graphql` (type/input/
  interface/enum/schema; поля Query/Mutation/Subscription → Function), `parse_openapi`
  (json через serde_json, yaml через serde_yaml_ng; paths×методы → Endpoint +
  парный `route:`-узел — совместим с dead-code Ф40; components/schemas → Struct;
  $ref → USES_SCHEMA; parameters/requestBody → Field). `resolve_bridges` —
  INFERRED-мосты: fetch/axios/requests path-литерал → SERVES_ENDPOINT к route:
  (только точные совпадения путей, нормализация `{id}`↔`:id`↔`<id>`), gql-поля →
  QUERIES_FIELD, proto rpc ↔ хендлер по snake/camel → PROVIDES_RPC.
- **Ф50. IaC: Terraform, Dockerfile, compose, K8s/Helm.** `parse_terraform`
  (resource/data/module/variable/output; depends_on → резолв по type.name по скану),
  `parse_dockerfile` (FROM → BaseImage, ARG/ENV → EnvVar, COPY → DEPENDS_ON file:),
  `parse_compose` (services → Service (svc:), image → BaseImage, build/depends_on →
  DEPENDS_ON, ports → Port, volumes/networks → MOUNTS), `parse_k8s` (документы с
  `kind:` → K8sResource; configMapRef/secretRef/serviceAccountName → DEPENDS_ON;
  selector↔labels → BINDS_SELECTOR; Helm-шаблоны — пометка `templated`, без рендера).
  Классификатор YAML: узлы создаются только при характерном корневом ключе
  (`kind:`/`services:`/`openapi:`) — CI-workflow (jobs:) и application.yaml не
  порождают узлов.
- **Ф51. Манифесты пакетов и граф внешних зависимостей.** Парсеры: Cargo.toml
  (toml-крейт; path-зависимости → file:, git → module:), package.json (+scripts →
  Script-узлы), pyproject.toml (PEP 621 + poetry + dependency-groups),
  requirements.txt (unpinned-строки), go.mod (require-блок, indirect), pubspec.yaml,
  composer.json. Рёбра file →(DEPENDS_ON)→ `pkg:<eco>:<name>` (ExternalPackage),
  вес: 1.0 точный пин / 0.5 диапазон / 0.3 dev-peer-build; версия в context ребра
  и description узла; lock-файлы исключены. `package_of_module` + слияние внешних
  импортов с pkg:-узлами (use serde_json + Cargo.toml → один узел с версией).
  tech_stack-маркеры: openapi/protobuf/graphql/docker/terraform/kubernetes
  (+ jupyter/solidity/zig при ≥2 файлах).
- **Ф52. Спец-языки: Jupyter, Solidity, Zig.** `.ipynb` — только code-ячейки через
  parse_python со сквозным line_offset (outputs не читаются, cap 5 МБ, узел Notebook);
  `.sol` — contract/interface/library, `is A, B` → INHERITS+IMPLEMENTS,
  modifier/event/error/constructor → Function, mapping → Mapping, using → USES_SCHEMA;
  `.zig` — fn/const-структуры, `@import("std")` → pkg:zig:std, test → label `test_*`
  (совместимо с dead-code).
- **Read-path (Ф53.1):** node_id включён в текстовый скоринг
  `project_graph_search` (поиск по `cssclass:`/`pkg:`/`route:`/`file:` по полному id);
  инфраструктурные типы (ExternalPackage/BaseImage/CssClass) исключены из кандидатов
  в god nodes; repo-map (`project_context mode=repo_map`) включает только файлы кода.

### Changed
- **Зависимости (ADR-AST-3, `cargo tree` — без тяжёлых транзитивных):** `toml` 0.9
  (Cargo.toml/pyproject.toml), `serde_yaml_ng` 0.10 (compose/k8s/openapi.yaml/pubspec).
- Внешние импорты кода теперь консолидируются в `pkg:`-узлы (раньше — `module:` без
  версий); инкрементальный первый скан после апгрейда рекомендуется полным.

## [1.7.1] — 2026-10-03

### Added
- **Безопасное хранилище секретов (Secrets Vault, v1.9, Фазы 56–59):**
  - Защищенный сейф с шифрованием XChaCha20-Poly1305 (AEAD) и мастер-ключом на базе Argon2id (m=64MiB, t=3). Мастер-ключ хранится исключительно в памяти (zeroize) и затирается по истечении TTL (дефолт 30 мин) или явной команде `lock`.
  - 5 новых MCP-инструментов (контракт 36 → 41): `secrets_status`, `secrets_set`, `secrets_get`, `secrets_delete`, `secrets_lock`.
  - Полная изоляция от конвейеров памяти, RAG-поиска, графа, дрима и синхронизации (ADR-21, ADR-22). Секреты никогда не попадают в бандлы синхронизации и контекст LLM.
  - CLI подкоманды `ob2h secrets`: `init`, `unlock`, `lock`, `status`, `rekey`, `list`, `show <name>`.
  - Безопасный локальный IPC (loopback TCP) для передачи разблокировки из CLI в работающий сервер без записи ключа на диск.
  - Миграция схемы БД M9: таблица `secrets` + kv verifier/salt/kdf_params.
- **`ob2h bench --mode code --project <id>`** — регрессионный bench по кодовому
  графу: PPR от семантических сидов против `data/bench/golden_code.jsonl`
  (15 кейсов по проекту ob2h; персональные данные, в git не входят). Инструмент
  калибровки PPR-весов (Ф54); **вердикт: `DEFAULT_PPR_WEIGHTS` не менялся** —
  эксперимент (uniform / дифференцированные / крайние веса) показал, что выдача
  не зависит от весов кодовых рёбер на данном наборе (цели находятся на этапе
  сидов); осмысленная калибровка требует multi-hop golden — бэклог. Числа —
  `docs/PLAN_v1.7_bench.md`.
- **React `className="..."` → `BINDS_CLASS`** (Ф55): статические строковые
  литералы в ts/tsx/js/jsx дают `BINDS_CLASS` (INFERRED) к `cssclass:{name}`
  (дедуп по имени на файл); шаблонные интерполяции и `clsx` сознательно не
  резолвим. `project_impact` по CSS-классу теперь показывает React-компоненты
  (live: 2530 TSX-потребителей на self-site-front).

### Fixed
- **AST-скан: функции с многострочными сигнатурами отсутствовали в графе** —
  построчный матч `rust_fn_re` молча пропускал `fn name(
 &self, ...)`; от
  этого страдали `parse_ts_js` и весь слой Ф49–Ф52 (self-scan ob2h:
  1146 → 1218 узлов). Матч по всему контенту; сигнатура в description = текст
  матча (`pub async fn …` сохранён — public API в dead-code не затронут).
- **PPR-сиды**: окно семантического поиска для сидов 10 → 50 — глобальный поиск
  без проектного фильтра вытеснял проекты-тёзки, PPR оставался без сидов
  (8/15 кейсов golden_code были пустыми).
- **Детерминизм `graph_search`/PPR-сидов**: тай-брейк по node id при равных
  скорах — итерация `HashMap` делала состав top-k случайным между запусками.

### Added
- **Безопасное хранилище секретов (Secrets Vault, v1.9, Фазы 56–59):**
  - Защищенный сейф с шифрованием XChaCha20-Poly1305 (AEAD) и мастер-ключом на базе Argon2id (m=64MiB, t=3). Мастер-ключ хранится исключительно в памяти (zeroize) и затирается по истечении TTL (дефолт 30 мин) или явной команде `lock`.
  - 5 новых MCP-инструментов (контракт 36 → 41): `secrets_status`, `secrets_set`, `secrets_get`, `secrets_delete`, `secrets_lock`.
  - Полная изоляция от конвейеров памяти, RAG-поиска, графа, дрима и синхронизации (ADR-21, ADR-22). Секреты никогда не попадают в бандлы синхронизации и контекст LLM.
  - CLI подкоманды `ob2h secrets`: `init`, `unlock`, `lock`, `status`, `rekey`, `list`, `show <name>`.
  - Безопасный локальный IPC (loopback TCP) для передачи разблокировки из CLI в работающий сервер без записи ключа на диск.
  - Миграция схемы БД M9: таблица `secrets` + kv verifier/salt/kdf_params.
- **AST-скан: ещё пять языков — Vue/Svelte, Scala, Lua, Elixir, Shell/Bash**
  (итого 18 расширений сверх базовых восьми). Vue/Svelte: `<script>`-блоки SFC
  переиспользуют `parse_ts_js` (новый параметр `line_offset` — номера строк
  символов считаются относительно всего файла, а не фрагмента; `parse_sfc`).
  Scala: imports, class/object/trait (+case-модификаторы), `extends X with A, B`
  (первая база → INHERITS, примешанные трейты → IMPLEMENTS, срез
  конструктор-аргументов и `[T]`-дженериков), функции. Lua: require (в т.ч.
  `local x = require("mod")`), функции `name`/`M.name`/`M:name`/`local function`.
  Elixir: alias/import/use/require → IMPORTS, defmodule → Module, defprotocol →
  Interface, def/defp/defmacro/defmacrop (defdelegate/defstruct и пр. не матчатся).
  Shell: source/. → IMPORTS (переменные `source "$f"` не резолвятся), функции в
  обеих формах — POSIX `name() {` и `function name`. Расширения vue/svelte/scala/
  lua/ex/exs/sh/bash добавлены в фильтры collect_files и вотчера. tech_stack-автодетект:
  vue/svelte — по зависимостям package.json, scala — build.sbt, elixir — mix.exs
  (для lua/shell маркеров не добавлено — слабые/шумные). +5 тестов (16 всего).
- **AST-скан: пять новых языков — C#, C/C++, Kotlin, Swift, Ruby** (детерминированные
  регэксп-парсеры в `src/project/ast.rs`, в стиле PHP/Dart/Java). C#: usings,
  class/record/struct/enum (первая база → INHERITS, остальные → IMPLEMENTS),
  interface, методы с модификаторами. C/C++: `#include`, class/struct (срез
  access-спецификаторов в базах), определения функций/методов с телом `{`
  (включая квалифицированные `Type::method` и списки инициализации) — расширения
  `c/cpp/cc/cxx/h/hpp/hxx` раньше собирались обходчиком, но молча не парсились
  (в `parse_file` не было ветки). Kotlin: imports (с алиасами `as`), class/object/
  interface, функции (включая extension-функции), базы с срезом конструктор-аргументов
  `Base(x, y)` (`strip_paren_groups`). Swift: imports (с `@testable`/typed-формами),
  class/struct/enum/extension (raw-value типы enum не порождают фиктивных
  IMPLEMENTS-рёбер), protocol → Interface, init. Ruby: require/require_relative,
  классы с наследованием `<`, модули, методы (`self.`, суффиксы `?`/`!`). Фильтры
  расширений синхронизированы в `collect_files` (ast.rs) и вотчере (watcher.rs);
  авто-детект tech_stack пополнился маркерами `*.csproj|*.sln` (csharp),
  `build.gradle.kts` (kotlin), `Package.swift` (swift), `Gemfile` (ruby),
  `CMakeLists.txt|Makefile` (cpp). +5 тестов в `tests/test_ast_extractor.rs`.
- **Синхронный порт в omnesagent-kag (Omnes-agent)**: все десять языков
  перенесены в `backend/crates/omnesagent-kag/src/ast/mod.rs` (плюс watcher.rs и
  новые `tests/test_ast_extractor.rs`) — там жил тот же парсер в состоянии до
  C#/C/C++/Kotlin/Swift/Ruby, включая ту же дыру с не парсившимися C/C++.

### Fixed
- **AST: диапазон строк TS/TSX-функций и классов (issue 3.4)**: `line_end`
  считается по балансу фигурных скобок (`ts_body_end`) — вложенные объекты,
  строки/комментарии и expression-body стрелки (`=> v + 1`) учтены;
  `line_end` больше не забывает `line_offset` для Vue/Svelte SFC. `project_impact`
  и repo-map по фронтенду получили реальные span вместо 1 строки. +1 тест.
- **Dead-code: точки входа (issue 3.5)**: исправлено направление исключения
  ROUTE/HANDLES-рёбер (`source_id`, а не `target_id` — FastAPI-роуты больше не
  шумят), в `entrypoint_reason` добавлены пути (`alembic/`, `migrations/`,
  `conftest`), имена lifecycle/dunder (`upgrade`/`downgrade`/`setup`/`teardown`/
  `__init__`), Pydantic/dataclass-модели и framework-декораторы (служебные
  `@property`/`@staticmethod`/… не считаются). +2 теста.

## [1.5.0] — 2026-09-18

### Added
- **Безопасное хранилище секретов (Secrets Vault, v1.9, Фазы 56–59):**
  - Защищенный сейф с шифрованием XChaCha20-Poly1305 (AEAD) и мастер-ключом на базе Argon2id (m=64MiB, t=3). Мастер-ключ хранится исключительно в памяти (zeroize) и затирается по истечении TTL (дефолт 30 мин) или явной команде `lock`.
  - 5 новых MCP-инструментов (контракт 36 → 41): `secrets_status`, `secrets_set`, `secrets_get`, `secrets_delete`, `secrets_lock`.
  - Полная изоляция от конвейеров памяти, RAG-поиска, графа, дрима и синхронизации (ADR-21, ADR-22). Секреты никогда не попадают в бандлы синхронизации и контекст LLM.
  - CLI подкоманды `ob2h secrets`: `init`, `unlock`, `lock`, `status`, `rekey`, `list`, `show <name>`.
  - Безопасный локальный IPC (loopback TCP) для передачи разблокировки из CLI в работающий сервер без записи ключа на диск.
  - Миграция схемы БД M9: таблица `secrets` + kv verifier/salt/kdf_params.
- **Фоновый AST-скан по MCP (MCP-only scan, запись в PLAN_v1.4 §6)**: `project_scan`
  больше не упирается в 60-с таймаут MCP-клиента — скан уходит в фоновый job
  (`src/project/scanjob.rs`): AST-скан → пересчёт God Nodes → векторизация узлов
  (хвост добивается циклами по 500, потолок 200 итераций). По умолчанию инструмент
  ждёт до 45 с (малые проекты успевают целиком), долгий скан отвечает `still running`
  и досматривается новым инструментом **`project_scan_status`** (job-статус + сводка
  из БД: ast_nodes/edges/god_nodes/pending_embedding/last_scanned). `wait=false` —
  мгновенный ack запуска. Повторный `project_scan` по идущему скану того же проекта
  идемпотентен (возвращает текущий job). Агенту больше не нужно уходить в CLI/логи/БД,
  чтобы инициировать или проверить построение AST-базы. Контракт: 35 → 36 инструментов,
  у `project_scan` новый опциональный аргумент `wait`. +тесты в `tests/test_mcp.rs`
  (статус-поллинг, wait=false, [Error] по несуществующему id). В ветку feat/v1.4
  вмержена линия релиза v1.4.0 (trust-флаг prefetch, актуализация доков), не
  попадавшая в ветку.

### Changed
- CLI `project scan` остаётся без изменений (ручные/скриптовые запуски), но больше
  не единственный способ досмотреть долгий скан из агента.

## [1.4.0] — 2026-09-13

### Added
- **Безопасное хранилище секретов (Secrets Vault, v1.9, Фазы 56–59):**
  - Защищенный сейф с шифрованием XChaCha20-Poly1305 (AEAD) и мастер-ключом на базе Argon2id (m=64MiB, t=3). Мастер-ключ хранится исключительно в памяти (zeroize) и затирается по истечении TTL (дефолт 30 мин) или явной команде `lock`.
  - 5 новых MCP-инструментов (контракт 36 → 41): `secrets_status`, `secrets_set`, `secrets_get`, `secrets_delete`, `secrets_lock`.
  - Полная изоляция от конвейеров памяти, RAG-поиска, графа, дрима и синхронизации (ADR-21, ADR-22). Секреты никогда не попадают в бандлы синхронизации и контекст LLM.
  - CLI подкоманды `ob2h secrets`: `init`, `unlock`, `lock`, `status`, `rekey`, `list`, `show <name>`.
  - Безопасный локальный IPC (loopback TCP) для передачи разблокировки из CLI в работающий сервер без записи ключа на диск.
  - Миграция схемы БД M9: таблица `secrets` + kv verifier/salt/kdf_params.
- **Trust в скоринге prefetch (аудит v1.3, §22.2) — за флагом, дефолт off**:
  `ContextOptions.trust_weight` + `OB2H_CONTEXT_TRUST_WEIGHT` (дефолт `0` — прежняя
  формула; `0.2` — слагаемое `trust` из плана v1.3). Механизм реализован и протестирован
  (`trust_boost_lifts_record_in_prefetch_scoring`, `default_trust_weight_keeps_relevance_order`),
  но выключен по bench-данным живой БД: на молодой trust-статистике (миграция M5 сегодня,
  ревизия дрима уже ставила −0.4/−0.5) включение веса 0.2 дало recall@5 0.569→0.417 (−27%),
  MRR 0.611→0.444 — за красной линией гейта ADR-13 (−10%/−15%). Решение о включении —
  после накопления ночных прогонов (`ob2h bench --mode history`), цифры — в
  `docs/bench_baseline.md`.
- **Ночная статистика bench (Ф35.2/30.3, доделано)**: каждый bench-прогон дописывает
  `data/bench/history.jsonl` (§4: ts/mode/recall/mrr/p95/db_size/embedding_backend/
  vec0/dream_sha); сервер раз в 24 ч сам гонит latency-бенч по golden-набору
  (`OB2H_BENCH_NIGHTLY=0` — off); `ob2h bench --mode history` — сводка с медианами
  p95 off/on и честным вердиктом 35.2. +2 теста (`tests/test_bench_history.rs`).
- **Communities, framework edges, связка с памятью (Фаза 40 / трек C PLAN_v1.4)**:
  зоны (label propagation + модулярность Q, детерминированный pure-Rust) в
  `project_report`; framework-эвристики ROUTE (axum/actix/FastAPI) и QUERIES_TABLE
  (SQLAlchemy `__tablename__`) с provenance=INFERRED; `memory_save` с project_id
  линкует упомянутые God Nodes/символы в meta.code_symbols (OneKE-lite);
  `project_context(mode=repo_map, with_memory=true)` / CLI `--memory` подмешивают
  high-trust память проекта; dead-code исключает маршруты (ROUTE/HANDLES).
  Модуль `src/graph/communities.rs`; +4 теста (`tests/test_track_c5.rs`).
- **Type-resolve lite + provenance (Фаза 39 / трек C PLAN_v1.4)**: лёгкий semantic
  pass Rust+Python на своём AST — резолв простых вызовов (same-file, импорты,
  алиасы `use x as y`/`from .m import x as y`) в CALLS-рёбра с provenance=RESOLVED;
  нерезолвленное остаётся без ребра (AMBIGUOUS). M8: provenance на graph_edges
  (EXTRACTED/RESOLVED/INFERRED; легаси-рёбра читаются как есть). Provenance в
  выдаче `project_call_path` и `project_impact`. +4 теста (`tests/test_typepass.rs`).
- **Edit-time blast radius, warn-only (Фаза 38 / трек C PLAN_v1.4)**: MCP-ресурс
  `project://current/blast-radius` + plugin-мост в prefetch — короткий warn-блок
  «правка `<symbol>`: затронуты <callers>» по последним изменённым символам
  (TTL 30 мин, kv-кэш `blast_hint:<project>`); флаг `OB2H_EDIT_BLAST=warn`
  (дефолт off), fail-open. Модуль `src/graph/blast.rs`; +3 теста (`tests/test_blast.rs`).
- **Repo-map под token budget (Фаза 37 / трек C PLAN_v1.4)**: `project_context
  mode=repo_map` — карта «файл → сигнатуры символов», уложенная в бюджет токенов
  (2k/4k/8k): PPR-ранжирование по file-dependency графу (прямые file→file IMPORTS +
  ко-импортная связность 1/|файлы модуля|), бинарный поиск максимального префикса
  под бюджет, query-фокус через PPR-сиды. CLI `ob2h project repo-map`. Дефолтный
  `project_context` без mode — прежний формат (совместимость).
  Модуль `src/graph/repomap.rs`; +4 теста (`tests/test_repomap.rs`).
- **Structural queries по кодовому графу (Фаза 36 / трек C PLAN_v1.4)**: новый
  MCP-инструмент **`project_call_path` (№35)** — явная цепочка вызовов/зависимостей
  `from→to` (BFS по `CALLS/IMPORTS/IMPLEMENTS/DEPENDS_ON`) либо callers/callees
  с глубиной; режимы `mode=callers|callees` в `project_graph_search`; CLI
  `ob2h project dead-code` и секция «Кандидаты в мёртвый код» в `project_report`
  (in-degree 0, исключая entrypoints: main, тесты, pub API; расширяется в Ф40).
  Модуль `src/graph/callpath.rs`; +5 тестов (`tests/test_callpath.rs`).
- **Латентность и гигиена (Фаза 35 PLAN_v1.4)**: bench-режим `--mode latency` —
  p50/p95 отдельно по `memories`, `graph_nodes` и эмбеддингу запроса (пол);
  автосохранение latency-секции в `docs/bench_baseline.md` (`--save-baseline`,
  recall-часть не затирается). **Эксперимент sqlite-vec** (35.1, флаг `OB2H_VEC0`):
  vec0-индекс над `graph_nodes` (`src/vector/vec0.rs`, `sqlite-vec 0.1.9`, режимы
  `int8`/`bit` через `OB2H_VEC0_MODE`, oversample `OB2H_VEC0_OS`), первый проход
  + рескоринг нашими векторами, CLI `ob2h vec0 build|stats|recall`. На копии живой
  БД: **recall@10 = 1.0000** при os=2 (критерий ≥ 0.99 выполнен), векторный скан
  566 → 192 мс (**2.9×**), end-to-end p95 2408 → 2093 мс (доминирует лексический
  полный скан, а не вектор) → флаг оставлен opt-in, разбор в
  `docs/ADR-35.1-sqlite-vec.md`. MCP tool annotations (35.3): `readOnlyHint` на 15
  read-only инструментов, `destructiveHint` на `memory_forget`/`dream_restore` —
  видны в `tools/list`, контракт аргументов не тронут. Ретеншн workspace-логов (35.4):
  daily-логи старше `OB2H_LOG_RETENTION_DAYS=90` упаковываются в
  `data/workspace/archive/YYYY-MM.jsonl.gz` при старте (архивация, не удаление;
  свежие и «чужие» файлы не трогаются). +5 тестов (`tests/test_f35.rs`) и
  +5 тестов vec0 (`tests/test_vec0.rs`, синтетика 10K: recall@10 int8 = 1.0000,
  bit = 0.30–0.54 — зафиксировано честно).
- **Sync v2 (Фаза 34 PLAN_v1.4)**: дельта-экспорт по курсору пира (`sync_state.last_export_at`)
  + `ob2h sync push --full` — полный бандл; заголовок несёт `version: 2`. В v2-бандл входят
  `memory_links` (с M7 soft-delete), `trust`, `last_feedback_at` — v1 их не возил; `ralph_*`/
  `ast_changes` по-прежнему вне (ADR-K6). **Поле-уровневый merge при apply**: `meta` —
  глубокое объединение (входящие ключи выигрывают), `access_count` — max; конфликт `content`
  всегда пишется в `sync/conflicts.jsonl` (журнал обоих направлений, дополняет счётчик 25.4),
  при `OB2H_SYNC_KEEP_LOSERS=1` проигравшая версия сохраняется в `meta.conflict_versions`
  (StateFuse, §8). v1-бандлы читаются по старой семантике. **`ob2h sync verify [--peer]`** —
  сверка без переноса: counts, trust_avg, контрольные суммы по `key`+`updated_at` (записи) и
  `from+to+kind+created_at+deleted_at` (рёбра), отчёт о дрейфе (удалённая сторона — по ssh,
  новые поля пира `data_dir`/`bin`). +6 тестов (`tests/test_sync_v2.rs`).
- **Typed edges в dream-ревизии (Фаза 32 PLAN_v1.4, миграция M7 — схема 6→7)**:
  вердикты ревизора становятся рёбрами — `contradicted`+related_key → `contradicts`,
  `outdated`+related_key → `supersedes` (направление от новой записи к старой, upsert
  без дублей на повторных дримах); `confirmed` — как раньше, только trust-bump.
  **Conflict-разметка**: в `memory_search` блок `[conflicts]` показывает спор целиком —
  обе стороны с trust и датой вердикта. **Belief-derivation lite**: LLM предлагает пары
  `causes` (флаг `OB2H_DREAM_BELIEF`, дефолт off — предложения только в дрим-отчёте).
  **Миграция V7**: `memory_links.deleted_at` — forget/merge рвут связи soft-delete'ом
  (tombstone реплицируется синком v2 в Ф34), чтения фильтруют удалённые, upsert
  оживляет. +7 тестов (`tests/test_typed_edges.rs`).
- **Ralph Knowledge Layer — ядро и окружение (Фазы 26–28 PLAN_v1.3, миграция M6 → схема v6)**:
  таблицы `ralph_runs`/`ralph_iterations`/`ralph_findings`/`ast_changes` (аддитивно,
  graph_nodes не пересоздавался — confidence сохранена, тест схемы). MCP-инструменты
  **№27–33**: `ralph_start`, `ralph_iteration` (авто-вердикт только по `tests_summary`
  — ADR-K4; идемпотентность по (run, task, n); AST-рескан с symbol-level дельтой;
  findings-маркеры Ponytail), `ralph_verdict`, `ralph_context` (спека → негативный
  опыт → reuse-кандидаты из AST → инварианты → god nodes; lite/full; выгрузка на диск
  + context_ref), `ralph_report` (debt-леджер, gain: reuse-hit rate), `ast_diff`,
  `ast_history`. Staleness-pass: изменённые символы → findings `stale` (повторно не
  перемечаются). CLI `ob2h ralph findings-to-memory --project <id> [--dry-run]` (FR-K12);
  doctor — сироты-раны; `omnes_stats` — блок ralph. Dream-фаза 3 (FR-K7): ревизия
  stale-findings LLM по свежей истории (reverified → verified source=dream; флаг
  `OB2H_DREAM_RALPH`, дефолт on; сводка в dream_runs.stats и коммит-сообщении).
  Скилл `skills/ralph-loop/SKILL.md` (лестница минимальности, red tests ≠ готово).
  `ralph_*`/`ast_changes` вне синк-бандлов (ADR-K6) — см. SYNC.md.
- **Надёжность и мультиагентность (Фаза 25 PLAN_v1.3)**: громкий FakeEmbedding —
  runtime-бэкенд в `omnes_stats` (`backend=fake|local_bert|api`), `[warn]` в выдаче
  `memory_search` при деградации, `ob2h doctor` — реальная канареечная проверка
  (загрузка модели + embed, красный статус при fallback). Мультиагентность:
  плагин `sync_turn(turn_author=..., **kwargs)` — автор хода в `meta.author`
  daily-записей; `memory_context`/`session_log`/`session_ingest` + опциональный
  `author` (записи с чужим meta.author исключаются из prefetch-блока). `sync status` —
  накопленный счётчик проигранных LWW-конфликтов. 25.3 (реранкер) отложена —
  ort-зависимость требует отдельного решения (ADR-14 §8).
- **PPR по памяти / движок Personalized PageRank (Фаза 33 PLAN_v1.4 + 29.1 v1.3)**:
  новый `src/graph/pagerank.rs` — generic итеративный PPR без новых зависимостей
  (damping клампится 0.5–0.85, ≤20 итераций, сходимость по L1, degree-normalization
  для hub-защиты, масса висячих узлов возвращается в персонализацию, веса по типу ребра
  `OB2H_PPR_WEIGHTS`, `normalize_entity` для схлопывания форм сущностей).
  Память как граф: `MemoryService::ppr_rank` (узлы — живые записи, рёбра — `memory_links`
  с весом kind × вес ребра, dual-seed: гибридные хиты + entity-фразы),
  `ppr_expand_records` и `ppr_context`. MCP: `memory_search mode=graph` (блок `[ppr]`
  вместо 1-hop, фолбэк на 1-hop), `graph_search mode=ppr` (PPR по графу знаний: dual-seed
  из матчинга, веса рёбер по типу через `OB2H_PPR_WEIGHTS`, проектный фильтр) и
  `graph_reason scope=memory|all` (PPR-подграф памяти,
  уверенность по trust × PPR-массе, лимиты 500 узлов / 1 с; без `scope` — прежний ответ
  по графу знаний). Новые настройки: `OB2H_PPR_WEIGHTS`, `OB2H_PPR_DAMPING`,
  `OB2H_GRAPH_REASON_MEMORY_MAX_NODES`, `OB2H_GRAPH_REASON_MEMORY_TIMEOUT_MS`.
  +9 юнит-тестов движка и 5 интеграционных (`tests/test_pagerank.rs`).
- **Save-time дедуп + `memory_merge` (Фаза 31 PLAN_v1.4, завершение — 31.1/31.4)**:
  `memory_save` без LLM находит топ-1 косинусного соседа — cos ≥ 0.98: identity-дубль,
  тихий UPDATE существующей записи (union meta, max importance, +1 access_count, свежая
  формулировка), новой строки нет; cos 0.75–0.98: подозрение → маркер
  `meta.merge_candidate` на новой записи (вердикт — офлайн в дриме). MCP-инструмент
  **`memory_merge` (№34)** `memory_merge(keys[], canonical_key?, note?)` — явное
  подтверждённое слияние (каноническая = максимум trust/importance или явно заданная):
  union meta, max importance, sum access, tombstone поглощённых с `meta.merged_into`,
  редирект memory_links. Единый движок `MemoryService::merge_records` используется и
  дрим-вердиктом merge (31.2). +3 теста на ScriptedEmbedding.
- **Офлайн-консолидация в дриме (Фаза 31 PLAN_v1.4, частично — 31.2/31.3/31.5)**:
  модуль `src/dream/consolidate.rs` — LLM-вердикты по группам `meta.merge_candidate`
  (`merge | keep_both | contradicts | supersedes`, исходы MELD; ≤5 групп за дрим):
  merge — union meta / max importance / sum access на канонической записи, tombstone
  поглощённой с `meta.merged_into` и редиректом memory_links; supersedes/contradicts —
  обе записи живы + typed edge (резерв 23.5 начинает работать, повторный дрим не
  дублирует рёбра). Отчёт — в `dream_status` (поле `consolidation` в stats дрима).
  Compaction раз в 30 дней (kv `compaction:last`): кластеры слабых записей
  (Jaccard ключей + косинус, ≤8, без high-trust/high-access) → summary-узел
  `hmem-digest/<дата>`, kind=summary на членов; оригиналы не трогаются. CLI
  `ob2h memory dedup [--dry-run]`: топ-1 косинусный сосед (0.98 identity / 0.75
  подозрение), без --dry-run ставит маркеры `merge_candidate` — слияние решает дрим
  или `memory_merge` (31.4, файлы mcp/* ждут коммита WIP Ф25). +6 тестов
  (test_consolidation.rs).
- **Ночной bench-гейт дрима (Фаза 30 PLAN_v1.4)**: после успешного автодрима прогон
  quick-набора golden set (15 кейсов, mode=context, бюджет `OB2H_BENCH_GATE_TIMEOUT_MS=3000`);
  относительное падение recall@5 >10% или MRR >15% против kv `bench:last` →
  `dream_restore` на workspace-коммит до дрима + алерт «ОТКАТ: …» в дрим-отчёт
  (dual-сигнал: падение только MRR — тоже откат). Timeout ≠ rollback: warning,
  `bench:last` не трогается. Workspace-инвариант: обвал tracked-файла (>50% строк
  относительно коммита до дрима) — тоже rollback (bench по БД порчу MD-файлов не видит).
  Гейт выключен по умолчанию (`OB2H_BENCH_GATE=1` — включить), без golden set — skip
  с warning. История прогонов: `data/bench/history.jsonl` (ts, gate, recall@5/10, MRR,
  p95, db_size_mb, embedding_backend, dream_sha); CLI `ob2h bench history [--last N]`;
  исход последнего гейта — в `dream_status` (поле `bench_gate` в stats). Счётчик
  `bench:runs` — для решения по реранкеру в Ф35.2.
- **Лёгкая база и бэкапы (Фаза 24 PLAN_v1.3)**: int8-квантование эмбеддингов v2
  (`[0x01][scale f32][i8 × dim]`, ~4× компактнее f32; dual-read по magic-байту, все
  писатели пишут v2); CLI `ob2h db quantize-embeddings [--dry-run]` (пре-бэкап + VACUUM;
  на копии живой БД: 963 → 619 МБ, recall без деградации); `ob2h backup --scope quick`
  (память+связи+kv+воркспейс, ~десятки МБ) и `ob2h backup verify <path>`
  (integrity_check + сверка счётчиков с живой БД); раздельная ротация
  `OB2H_BACKUP_KEEP_FULL=3` / `OB2H_BACKUP_KEEP_QUICK=14`.
- **Trust и feedback-петля (Фаза 23 PLAN_v1.3, миграция M5 → схема v6)**: колонки
  `memories.trust` (дефолт 0.5) и `last_feedback_at`; таблица `memory_links`
  (kind: same_project|entity|category|manual; contradicts|causes|supersedes — резерв).
  touch/search/prefetch подтверждает записи (trust +0.02, кламп 1.0); decay гасит trust
  тем же фактором; при trust < 0.15 запись помечается `meta.candidate_for_forget=1`
  (никаких автоудалений). Dream-ревизия: 10 записей с минимальным trust → LLM-вердикты
  confirmed +0.1 / outdated −0.4 / contradicted −0.5 (флаг `OB2H_DREAM_MEMORY_REVISION`,
  дефолт on; дедуп-правило builtin в промпте дрима). Автосвязи при `memory_save`
  (до 5 свежих same_project + category), каскадное удаление связей при forget.
- **MCP-инструмент `memory_feedback` (№26)**: `memory_feedback(key, verdict:
  helpful|unhelpful|outdated, note?)` → trust +0.15/−0.2/−0.3, лог в `meta.feedback`.
- **`memory_search` + параметр `related`**: 1-hop соседи по memory_links отдельным
  блоком `[related]` (аддитивно, дефолт off).
- **CLI `ob2h bench`** (Фаза 21 PLAN_v1.3): регрессионный контур retrieval — golden set
  (`data/bench/golden.jsonl`, 36 кейсов), метрики recall@k / MRR / доля пустых / p50-p95
  латентности, режимы `search` (гибридный memory_search) и `context` (build_context),
  вывод таблица/JSON/markdown, `--save-baseline`. Baseline живой БД: search recall@5 0.222,
  MRR 0.198, p50 70 мс; context recall 0.833, MRR 0.861 — см. `docs/bench_baseline.md`.
- **Security**: `workspace_read`/`workspace_write` изолированы внутри workspace
  (запрет абсолютных путей и `..` — устранён path traversal), +6 тестов.

### Changed
- **`memory_context` / `build_context` — честный prefetch (Фаза 22 PLAN_v1.3)**:
  при непустом `query` блок `<agent_memory>` собирается гибридным пулом
  (FTS5-trigram + cosine, RRF k=60) со скорингом
  `0.35*rel + 0.25*importance + 0.1*trust(конст.) + 0.1*recency + 0.1*log1p(access)`,
  MMR-диверсификацией (λ=0.7) и бюджетом символов (обрезка по record-границам в Rust,
  маркер `…[truncated N records]`); пустой/тривиальный запрос — прежний importance-fallback.
  **Контракт**: `memory_context` получил опциональный `max_chars` (по умолчанию —
  `OB2H_PREFETCH_MAX_CHARS=8000`; `max_tokens` сохранён); touch_access инкрементирует
  только записи, вошедшие в блок. Конфиги: `OB2H_PREFETCH_MAX_CHARS`, `OB2H_HALF_LIFE_DAYS=90`.
  Замеры до/после — в `docs/bench_baseline.md`.

## [1.2.0] — 2026-09-03

### Added
- **Безопасное хранилище секретов (Secrets Vault, v1.9, Фазы 56–59):**
  - Защищенный сейф с шифрованием XChaCha20-Poly1305 (AEAD) и мастер-ключом на базе Argon2id (m=64MiB, t=3). Мастер-ключ хранится исключительно в памяти (zeroize) и затирается по истечении TTL (дефолт 30 мин) или явной команде `lock`.
  - 5 новых MCP-инструментов (контракт 36 → 41): `secrets_status`, `secrets_set`, `secrets_get`, `secrets_delete`, `secrets_lock`.
  - Полная изоляция от конвейеров памяти, RAG-поиска, графа, дрима и синхронизации (ADR-21, ADR-22). Секреты никогда не попадают в бандлы синхронизации и контекст LLM.
  - CLI подкоманды `ob2h secrets`: `init`, `unlock`, `lock`, `status`, `rekey`, `list`, `show <name>`.
  - Безопасный локальный IPC (loopback TCP) для передачи разблокировки из CLI в работающий сервер без записи ключа на диск.
  - Миграция схемы БД M9: таблица `secrets` + kv verifier/salt/kdf_params.
- **Zero-Config Автодетект и Сессионный Контекст (Фаза 16)**:
  - Автоматическое определение корня проекта вверх по директориям (`find_project_root`) по маркерам `Cargo.toml`, `package.json`, `go.mod`, `pyproject.toml`, `composer.json` и др.
  - Автоматическая регистрация проекта при MCP-инициализации (`initialize`) на базе `rootUri` / `workspaceFolders` / `current_dir()`.
  - Привязка активного проекта к сессии (`active_project_id` и `active_workspace`) — во всех инструментах параметр `project_id`/`id` стал опциональным.
- **Честный инкрементальный AST-скан и поддержка `.gitignore` (Фаза 17)**:
  - Таблица `project_files` для отслеживания SHA-256 хэшей и mtime файлов: повторный скан 1 000+ файлов занимает <30 мс.
  - Честная обработка удалённых файлов (пометка нод и рёбер как `deleted_at`).
  - Интеграция библиотеки `ignore` (обход файлов строго по правилам `.gitignore` без замусоривания графа артефактами сборки `target/`, `node_modules/`, `.git/`).
- **Реактивная автоматизация (Фаза 18)**:
  - Фоновый `ProjectWatcher` на базе `notify`: автоматический ре-скан при сохранении исходного кода в IDE с дебаунсом 500 мс.
  - Установка Git-хуков (`post-commit`, `post-merge`, `post-checkout`) через `ob2h project hook install`.
  - Фоновый `AutoSyncWorker`: автоматическая периодическая репликация с VPS по расписанию.
  - Команда `ob2h doctor [--fix]`: глубокая диагностика БД, FTS5, Candle, 7 AI-агентов, Git-хуков и автоматический фикс.
- **Семантический поиск по коду и Протокольные возможности MCP (Фаза 19)**:
  - Векторное индексирование узлов кода моделью Candle MiniLM 384d (`embed_unembedded_nodes`).
  - Гибридный поиск по кодовому графу `project_graph_search` в режимах `hybrid` (RRF $k=60$), `text`, `vector`.
  - Реализация нативных MCP Resources (`resources/list`, `resources/read`): `project://current/overview`, `project://current/god-nodes`, `project://current/schema`, `memory://context`.
  - Реализация нативных MCP Prompts (`prompts/list`, `prompts/get`): `explain_component`, `plan_feature`.
- **Графовая архитектурная аналитика и Безопасность рефакторинга (Фаза 20)**:
  - Новый 25-й MCP-инструмент `project_impact`: анализ радиуса изменений (Blast Radius), BFS-обход обратных зависимостей, дерево потребителей и оценка риска (`Low`, `Medium`, `High`).
  - Детектор циклических зависимостей алгоритмом Тарьяна (Tarjan's SCC) в графе проекта.
  - Метрики связанности и стабильности компонентов Роберта Мартина ($C_a, C_e, I$).
  - 50 всеобъемлющих интеграционных тестов Rust (`cargo test`).

## [1.1.0] — 2026-09-01

### Added
- **Безопасное хранилище секретов (Secrets Vault, v1.9, Фазы 56–59):**
  - Защищенный сейф с шифрованием XChaCha20-Poly1305 (AEAD) и мастер-ключом на базе Argon2id (m=64MiB, t=3). Мастер-ключ хранится исключительно в памяти (zeroize) и затирается по истечении TTL (дефолт 30 мин) или явной команде `lock`.
  - 5 новых MCP-инструментов (контракт 36 → 41): `secrets_status`, `secrets_set`, `secrets_get`, `secrets_delete`, `secrets_lock`.
  - Полная изоляция от конвейеров памяти, RAG-поиска, графа, дрима и синхронизации (ADR-21, ADR-22). Секреты никогда не попадают в бандлы синхронизации и контекст LLM.
  - CLI подкоманды `ob2h secrets`: `init`, `unlock`, `lock`, `status`, `rekey`, `list`, `show <name>`.
  - Безопасный локальный IPC (loopback TCP) для передачи разблокировки из CLI в работающий сервер без записи ключа на диск.
  - Миграция схемы БД M9: таблица `secrets` + kv verifier/salt/kdf_params.
- **Поддержка языков PHP, Dart и Java в AST-графе кода** (`src/project/ast.rs`):
  - PHP (`.php`): парсинг `class`, `interface`, `trait`, функций/методов, `use`-импортов, `extends`, множественного `implements`.
  - Dart / Flutter (`.dart`): парсинг `class`, `mixin`, функций/методов, `import`/`export`, `with`, `implements`.
  - Java (`.java`): парсинг `package`, `import`, `class`, `interface`, `enum`, `record`, методов и связей наследования/реализации.
  - Полный набор юнит-тестов для новых парсеров в `tests/test_ast_extractor.rs`.

## [1.0.0] — 2026-08-30

### Fixed
- **Плагин Hermes: автоподстановка ключа агента в `ob2h serve`** (`plugin/ob2h/__init__.py`).
  Раньше плагин спавнил ob2h с `OB2H_DATA_DIR`, но без `OB2H_LLM_API_KEY` — процесс от
  плагина оставался без ключа, и дриминг/LLM-инструменты падали с
  `401 Authentication Fails (governor)`. Теперь плагин сам резолвит и прокидывает
  `OB2H_LLM_API_KEY/OB2H_LLM_MODEL/OB2H_LLM_BASE_URL` в дочерний процесс: приоритет —
  окружение Hermes > ob2h.json > `.env` агента ($HERMES_HOME/.env, ключ по конвенции
  DEEPSEEK_API_KEY). Юнит-тесты: 4 новых на `_llm_child_env` (20 всего).

### Added
- **Безопасное хранилище секретов (Secrets Vault, v1.9, Фазы 56–59):**
  - Защищенный сейф с шифрованием XChaCha20-Poly1305 (AEAD) и мастер-ключом на базе Argon2id (m=64MiB, t=3). Мастер-ключ хранится исключительно в памяти (zeroize) и затирается по истечении TTL (дефолт 30 мин) или явной команде `lock`.
  - 5 новых MCP-инструментов (контракт 36 → 41): `secrets_status`, `secrets_set`, `secrets_get`, `secrets_delete`, `secrets_lock`.
  - Полная изоляция от конвейеров памяти, RAG-поиска, графа, дрима и синхронизации (ADR-21, ADR-22). Секреты никогда не попадают в бандлы синхронизации и контекст LLM.
  - CLI подкоманды `ob2h secrets`: `init`, `unlock`, `lock`, `status`, `rekey`, `list`, `show <name>`.
  - Безопасный локальный IPC (loopback TCP) для передачи разблокировки из CLI в работающий сервер без записи ключа на диск.
  - Миграция схемы БД M9: таблица `secrets` + kv verifier/salt/kdf_params.
- **Проектная память и детерминированный AST-граф кода** (Фазы 10-13, вдохновлено Graphify):
  - Таблица `projects` в SQLite (миграция M3) с поддержкой изоляции памяти и сущностей по `project_id`.
  - Высокопроизводительный статический AST-парсер (`AstCodeExtractor`) для Rust, Python, TypeScript/JavaScript, Go, SQL. Извлекает классы, структуры, интерфейсы, трейты, функции, таблицы и связи (`DEFINES`, `IMPORTS`, `INHERITS`, `FOREIGN_KEY_TO`) со 100% точностью (`provenance: 'ast'`, `confidence: 1.0`) без расхода токенов LLM.
  - Графовая аналитика и выявление центральных узлов («God Nodes») по Degree & In-degree Centrality.
  - Сжатые архитектурные дайджесты (`project_report`) и блок `<project_context>` для системного промпта агента.
- **5 новых MCP-инструментов** (всего 24 инструмента):
  - `project_init` — регистрация и настройка проекта.
  - `project_scan` — детерминированное AST-сканирование кодовой базы и индексация в граф.
  - `project_context` — генерация архитектурного контекста с God Nodes для промпта агента.
  - `project_graph_search` — фильтрованный поиск по графу кода с указанием файлов и строк.
  - `project_report` — подробный Markdown-дайджест кодовой базы.
- **Мультиагентный установщик и CLI-менеджер (`ob2h agent`)**:
  - Поддержка подключения в 1 клик для всех популярных AI-ассистентов: Claude Code, Cursor, Windsurf, ZCode, Gemini CLI / Antigravity, Qwen Code, OpenCode, Hermes.
  - Команды `ob2h agent install [--agent <name>|--all] [--path <project_dir>]` и `ob2h agent status`.
  - Команды `ob2h project init/scan/list/report`.

## [0.9.0] — 2026-08-23

### Added
- **Безопасное хранилище секретов (Secrets Vault, v1.9, Фазы 56–59):**
  - Защищенный сейф с шифрованием XChaCha20-Poly1305 (AEAD) и мастер-ключом на базе Argon2id (m=64MiB, t=3). Мастер-ключ хранится исключительно в памяти (zeroize) и затирается по истечении TTL (дефолт 30 мин) или явной команде `lock`.
  - 5 новых MCP-инструментов (контракт 36 → 41): `secrets_status`, `secrets_set`, `secrets_get`, `secrets_delete`, `secrets_lock`.
  - Полная изоляция от конвейеров памяти, RAG-поиска, графа, дрима и синхронизации (ADR-21, ADR-22). Секреты никогда не попадают в бандлы синхронизации и контекст LLM.
  - CLI подкоманды `ob2h secrets`: `init`, `unlock`, `lock`, `status`, `rekey`, `list`, `show <name>`.
  - Безопасный локальный IPC (loopback TCP) для передачи разблокировки из CLI в работающий сервер без записи ключа на диск.
  - Миграция схемы БД M9: таблица `secrets` + kv verifier/salt/kdf_params.
- **Синхронизация двух инстансов PC ↔ VPS** (ADR-9): инкрементальные gzip-бандлы JSONL
  поверх SSH/manual, `ob2h sync status/export/import/apply-inbox/push/pull`.
  LWW по `updated_at` + tie-break по приоритету `origin`, tombstones, идемпотентность
  по bundle_id, авто-бэкап перед каждым новым бандлом, эмбеддинги в бандле
  (или re-embed локальной моделью). Фаза автодрима `after_dream` (best-effort).
- **Миграция M2** (аддитивная): `origin`/`deleted_at`/`updated_at` +
  `sync_state`; авто-бэкап `pre-v08-*.db` перед миграцией живой БД; даунгрейт-безопасно.
- **Tombstones**: `memory_forget`/`purge_weak` реплицируют удаление, поиск и контекст
  фильтруют удалённое, физическая чистка — в maintenance автодрима (retention×2).
- **CLI `ob2h skill install`**: скилл из репо (`skills/ob2h/`) деплоится в Hermes
  с подстановкой путей машины (единый исходник Windows/Linux).
- Обвязка синка: systemd-таймер (`scripts/vps/`), Task Scheduler-скрипт
  (`scripts/pc/`), образец `peers.json`.
- SQLite `busy_timeout`, `origin=''`-семантика («строка этого узла»).

### Changed
- AGENTS.md/docs приведены к Rust-реальности; HERMES_INTEGRATION.md переписан
  (режимы 0/A/B, синк, обновление); ARCHITECTURE.md актуализирован (плагин, sync,
  M2-схема, 19 инструментов); новый гайд `docs/SYNC.md` (кому нужно, настройка,
  конфликты, безопасность); README — раздел синхронизации и сценарии.

## [0.8.0] — 2026-08-23

### Added
- **Безопасное хранилище секретов (Secrets Vault, v1.9, Фазы 56–59):**
  - Защищенный сейф с шифрованием XChaCha20-Poly1305 (AEAD) и мастер-ключом на базе Argon2id (m=64MiB, t=3). Мастер-ключ хранится исключительно в памяти (zeroize) и затирается по истечении TTL (дефолт 30 мин) или явной команде `lock`.
  - 5 новых MCP-инструментов (контракт 36 → 41): `secrets_status`, `secrets_set`, `secrets_get`, `secrets_delete`, `secrets_lock`.
  - Полная изоляция от конвейеров памяти, RAG-поиска, графа, дрима и синхронизации (ADR-21, ADR-22). Секреты никогда не попадают в бандлы синхронизации и контекст LLM.
  - CLI подкоманды `ob2h secrets`: `init`, `unlock`, `lock`, `status`, `rekey`, `list`, `show <name>`.
  - Безопасный локальный IPC (loopback TCP) для передачи разблокировки из CLI в работающий сервер без записи ключа на диск.
  - Миграция схемы БД M9: таблица `secrets` + kv verifier/salt/kdf_params.
- **MCP-инструмент `session_ingest`** (19-й, в конец списка): массовая запись транскрипты
  сессии парами user/assistant в daily-лог с дедупом по `(session_id, позиция сообщения)`
  (kv-счётчик) — повторный вызов с полной транскриптой добавляет только хвост. Роли кроме
  user/assistant пропускаются. Контракт старых 18 инструментов не изменился (снапшот-тест
  `tools/list`).
- **MemoryProvider-плагин для Hermes** (`plugin/ob2h/`, Python stdlib-only): долгоживущий
  subprocess `ob2h serve` + JSON-RPC/stdio. Автоматически, без инициативы модели:
  `sync_turn` → `session_ingest` каждый ход; `on_session_end`/`on_pre_compress` → полная
  транскрипта; `queue_prefetch`/`prefetch` → инъекция `<agent_memory>` перед ходом
  (+ `recall_status` 🧠); `get_tool_schemas` → инструменты ob2h (кроме автоматических
  session_log/session_ingest/memory_search/memory_context); `on_memory_write` — зеркало
  builtin-памяти. Non-primary контексты (cron/subagent) не пишут. Рестарт subprocess
  с backoff, health-ping 60с, деградация без падения агента.
- **CLI `ob2h plugin install|uninstall|status`**: деплой плагина в `$HERMES_HOME/plugins/ob2h/`,
  `ob2h.json` пинит binary/data_dir; конфиг Hermes не правится — печатает сниппет
  `memory.provider: ob2h` для ручной вставки.
- SQLite `busy_timeout=5000` (Mode B: плагин + mcp_servers одновременно).

### Tests
- Rust: session_ingest (пары/дедуп/хвост/ошибки контракта), снапшот tools/list.
- Python: 16 тестов — RPC-клиент против фейк-сервера (handshake/таймаут/рестарт),
  провайдер (аккумулятор, gating, схемы, prefetch), интеграция с реальным `ob2h serve`.

## [0.1.1] — 2026-08-18

### Added
- **Безопасное хранилище секретов (Secrets Vault, v1.9, Фазы 56–59):**
  - Защищенный сейф с шифрованием XChaCha20-Poly1305 (AEAD) и мастер-ключом на базе Argon2id (m=64MiB, t=3). Мастер-ключ хранится исключительно в памяти (zeroize) и затирается по истечении TTL (дефолт 30 мин) или явной команде `lock`.
  - 5 новых MCP-инструментов (контракт 36 → 41): `secrets_status`, `secrets_set`, `secrets_get`, `secrets_delete`, `secrets_lock`.
  - Полная изоляция от конвейеров памяти, RAG-поиска, графа, дрима и синхронизации (ADR-21, ADR-22). Секреты никогда не попадают в бандлы синхронизации и контекст LLM.
  - CLI подкоманды `ob2h secrets`: `init`, `unlock`, `lock`, `status`, `rekey`, `list`, `show <name>`.
  - Безопасный локальный IPC (loopback TCP) для передачи разблокировки из CLI в работающий сервер без записи ключа на диск.
  - Миграция схемы БД M9: таблица `secrets` + kv verifier/salt/kdf_params.
- **dream-extract**: во время дрима сущности и отношения извлекаются из новых
  записей сессий в общий граф (`OB2H_DREAM_EXTRACT_ENABLED`, по умолчанию вкл).
  Сессии и документы теперь populate один граф с дедупом по label|type.
- **Локальные эмбеддинги**: fastembed 0.8.0 установлен и проверен на Python 3.14;
  модель `paraphrase-multilingual-MiniLM-L12-v2` (0.22 ГБ, 384d) скачана и
  протестирована на русском (semantic-тест в `tests/test_embedding_local.py`,
  маркер `embeds`). Дефолт конфига исправлен с недоступного multilingual-e5-small.
- Документированы альтернативы эмбеддингов: LM Studio embeddinggemma-300m-qat
  (уже скачана у владельца) и Ollama mxbai-embed-large через `OB2H_EMBED_PROVIDER=api`.

## [0.1.0] — 2026-08-18

Первая рабочая версия: локальное MCP-хранилище знаний для Hermes (stdio).

### Added
- **Безопасное хранилище секретов (Secrets Vault, v1.9, Фазы 56–59):**
  - Защищенный сейф с шифрованием XChaCha20-Poly1305 (AEAD) и мастер-ключом на базе Argon2id (m=64MiB, t=3). Мастер-ключ хранится исключительно в памяти (zeroize) и затирается по истечении TTL (дефолт 30 мин) или явной команде `lock`.
  - 5 новых MCP-инструментов (контракт 36 → 41): `secrets_status`, `secrets_set`, `secrets_get`, `secrets_delete`, `secrets_lock`.
  - Полная изоляция от конвейеров памяти, RAG-поиска, графа, дрима и синхронизации (ADR-21, ADR-22). Секреты никогда не попадают в бандлы синхронизации и контекст LLM.
  - CLI подкоманды `ob2h secrets`: `init`, `unlock`, `lock`, `status`, `rekey`, `list`, `show <name>`.
  - Безопасный локальный IPC (loopback TCP) для передачи разблокировки из CLI в работающий сервер без записи ключа на диск.
  - Миграция схемы БД M9: таблица `secrets` + kv verifier/salt/kdf_params.
- **Ядро хранения** (`config/db/vector/embedding`): SQLite WAL с версионными
  миграциями, FTS5-trigram (русский из коробки), вектора BLOB+numpy с косинусным
  поиском, провайдеры эмбеддингов fastembed (CPU, без torch) и OpenAI-совместимый API.
- **Память**: гибридный поиск FTS+вектор со слиянием RRF k=60, важность с затуханием
  и очисткой слабых, блок `<agent_memory>` для промпта (порт MemoryService).
- **Workspace**: MEMORY/SOUL/USER.md, history.jsonl с курсорами, git-история правок
  с восстановлением (порт MemoryStore + GitStore).
- **Консолидация сессий**: триггер по бюджету токенов, суммаризация LLM с raw-фолбэком,
  инструмент `session_log` (порт Consolidator).
- **Граф знаний KAG-lite**: чанкинг 3000/300 по предложениям, LLM-экстракция
  сущностей/отношений, инференс отношений по описаниям (~44 шаблона), фильтр мусора,
  дедуп-апсерт, гибридный поиск с 1-hop соседями, `graph_reason` с confidence
  (порт OneKE + KAGReasoningService, PG-путь).
- **Дриминг**: двухфазный Dream (анализ → агентный цикл точечных правок MD ≤10 итераций
  → git-коммит), AutoDreamWorker с гейтами 4ч/10 событий/lock(stale 1ч) и ретеншном
  daily-логов (порт Dream + AutoDreamWorker).
- **MCP-инструменты** (19): memory_save/search/update/forget/context,
  workspace_read/write, session_log, knowledge_extract, graph_search/reason/stats,
  dream_run/status/log/restore, omnes_stats/backup.
- **Служебное**: бэкапы VACUUM INTO + workspace с ротацией 14, CLI
  (`python -m ob2h.dream_cli run|status|backup`), логирование с ротацией.
- 102 теста (юнит + интеграционные через живой stdio MCP-клиент), ruff чисто.

## [0.0.1] — 2026-08-18

### Added
- **Безопасное хранилище секретов (Secrets Vault, v1.9, Фазы 56–59):**
  - Защищенный сейф с шифрованием XChaCha20-Poly1305 (AEAD) и мастер-ключом на базе Argon2id (m=64MiB, t=3). Мастер-ключ хранится исключительно в памяти (zeroize) и затирается по истечении TTL (дефолт 30 мин) или явной команде `lock`.
  - 5 новых MCP-инструментов (контракт 36 → 41): `secrets_status`, `secrets_set`, `secrets_get`, `secrets_delete`, `secrets_lock`.
  - Полная изоляция от конвейеров памяти, RAG-поиска, графа, дрима и синхронизации (ADR-21, ADR-22). Секреты никогда не попадают в бандлы синхронизации и контекст LLM.
  - CLI подкоманды `ob2h secrets`: `init`, `unlock`, `lock`, `status`, `rekey`, `list`, `show <name>`.
  - Безопасный локальный IPC (loopback TCP) для передачи разблокировки из CLI в работающий сервер без записи ключа на диск.
  - Миграция схемы БД M9: таблица `secrets` + kv verifier/salt/kdf_params.
- Каркас проекта: план разработки, правила, docs, codegraph, pyproject.
