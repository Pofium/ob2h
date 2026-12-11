# Архитектура OB2H

Архитектура локального MCP-хранилища знаний для Hermes (Rust; базовый документ —
v0.9, дополнен v1.4 — см. аддендум ниже). Решения зафиксированы в `PLAN.md` §1
(ADR-1…ADR-8) и §6 (ADR-9…ADR-11 и далее: синхронизация, MemoryProvider-плагин,
tombstones, bench-гейт ADR-13, sqlite-vec ADR-14/35.1, Ralph ADR-K1…K6).
Источники портирования — `REFERENCE_omnesbot.md`.

---

## 1. Компоненты

Два способа подключения к Hermes (подробно — `HERMES_INTEGRATION.md`):

```
            Режим A (целевой): MemoryProvider-плагин          Режим 0/фолбэк: MCP stdio
            ┌──────────────────────────────┐                 ┌──────────────────────┐
            │ Hermes ($HERMES_HOME/        │                 │ Hermes config.yaml   │
            │   plugins/ob2h/, Python)     │                 │   mcp_servers.ob2h   │
            │  prefetch → <agent_memory>   │                 │  mcp__ob2h__* tools  │
            │  sync_turn → session_ingest  │                 └──────────┬───────────┘
            │  get_tool_schemas → ob2h-*   │                            │ JSON-RPC/stdio
            └───────────────┬──────────────┘                            │
                            │ JSON-RPC/stdio (долгоживущий subprocess)  │
                            ▼                                           ▼
┌─────────────────────────────────────────────────────────────────────────────────┐
│ ob2h serve (один Rust-бинарник; конкурентная обработка JSON-RPC)                │
│                                                                                  │
│  Инструменты (см. §4):                                                          │
│  ├─ память:      memory_save/search/update/forget/context                       │
│  ├─ workspace:   workspace_read/write, session_log, session_ingest              │
│  ├─ граф:        knowledge_extract, graph_search/reason/stats                   │
│  ├─ дриминг:     dream_run/status/log/restore                                   │
│  └─ сервис:      omnes_stats, omnes_backup                                      │
│                                                                                  │
│  Сервисы (src/)                                                                 │
│  ├─ memory/     ── гибридный поиск (FTS5+вектор, RRF k=60), tombstones          │
│  ├─ consolidator── суммаризация сессий по бюджету токенов                       │
│  ├─ extractor   ── чанкинг → LLM-извлечение сущностей (OneKE-lite)              │
│  ├─ graph/      ── граф знаний KAG-lite, дедуп sha256(label|type), эмбеддинги   │
│  ├─ dream/      ── фаза 1 (анализ) + фаза 2 (агентные правки) + autodream       │
│  │                 (гейты 4ч/10 событий/lock; maintenance: decay/purge/tombstones)│
│  ├─ sync/       ── бандлы PC↔VPS: export/import/push/pull, LWW (ADR-9)          │
│  ├─ llm/        ── OpenAI-совместимый API (единственная сеть)                   │
│  ├─ embedding/  ── Candle MiniLM (in-process, CPU) | API /embeddings            │
│  └─ backup/     ── VACUUM INTO + workspace, ротация 14                          │
│                                                                                  │
│  Хранилища                                                                       │
│  ├─ SQLite data/ob2h.db (WAL, busy_timeout; FTS5-trigram; BLOB-вектора)         │
│  ├─ Файлы data/workspace/ (MD + history.jsonl + daily/*.jsonl + курсоры)        │
│  ├─ git data/workspace/.git (авто-коммиты дрима, restore)                       │
│  └─ data/sync/ (peers.json, бандлы outbox/inbox)                                │
└─────────────────────────────────────────────────────────────────────────────────┘
```

Жизненный цикл: процесс поднимается Hermes'ом (MCP-спавн или плагин), инструменты
доступны в чате; AutoDreamWorker и after_dream-синк живут внутри процесса.
CLI (`ob2h …`) открывает ту же БД параллельно — WAL + busy_timeout это позволяют.

## 2. Схема SQLite (`data/ob2h.db`)

Версионные миграции в `src/db/schema.rs` (версия в `kv.schema_version`).
M1 — базовые таблицы; M2 (v0.9) — аддитивные колонки синхронизации + `sync_state`,
перед применением на живой БД создаётся бэкап `backups/pre-v08-*.db`.

```sql
CREATE TABLE kv (key TEXT PRIMARY KEY, value TEXT NOT NULL);
-- версия схемы, размерность эмбеддингов, дедуп session_ingest, watermark'ы…

-- Факты памяти (порт agent_memories из OmnesBOT)
CREATE TABLE memories (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  key TEXT UNIQUE NOT NULL,            -- стабильный ключ дедупа
  content TEXT NOT NULL,
  category TEXT DEFAULT 'general',
  importance REAL DEFAULT 0.5,         -- 0..1, decay + purge по порогам
  source TEXT,                         -- chat|dream|extract|manual|sync|hermes-builtin
  meta TEXT,
  embedding BLOB,                      -- float32[d], little-endian
  created_at TEXT, updated_at TEXT,
  access_count INTEGER DEFAULT 0,
  last_accessed TEXT,
  -- M2 (синк):
  origin TEXT NOT NULL DEFAULT '',     -- '' = «этот узел»; иначе pc/vps/…
  deleted_at TEXT                      -- tombstone: скрыт из поиска, реплицируется
);

CREATE TABLE memory_relations (
  source_key TEXT NOT NULL REFERENCES memories(key) ON DELETE CASCADE,
  target_key TEXT NOT NULL REFERENCES memories(key) ON DELETE CASCADE,
  relation_type TEXT NOT NULL,
  weight REAL DEFAULT 1.0,
  UNIQUE (source_key, target_key, relation_type)
);  -- локальная, не синхронизируется (выводится дримом заново)

CREATE TABLE documents (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  title TEXT, path TEXT, meta TEXT, created_at TEXT
);  -- не синхронизируются: ре-ингестируемы knowledge_extract
CREATE TABLE chunks (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  doc_id INTEGER NOT NULL REFERENCES documents(id) ON DELETE CASCADE,
  ordinal INTEGER NOT NULL, text TEXT NOT NULL,
  embedding BLOB, created_at TEXT
);

-- Граф знаний (PG-путь KAG без Neo4j)
CREATE TABLE graph_nodes (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  node_id TEXT UNIQUE NOT NULL,        -- sha256(label|type) — дедуп при экстракции
  label TEXT NOT NULL,
  node_type TEXT NOT NULL,             -- Person|Organization|Location|Event|Concept|Artifact|Other
  description TEXT,
  val INTEGER DEFAULT 1,               -- счётчик упоминаний
  embedding BLOB,                      -- "{label}: {description}"
  created_at TEXT, updated_at TEXT,
  origin TEXT NOT NULL DEFAULT '',     -- M2
  deleted_at TEXT                      -- M2
);
CREATE TABLE graph_edges (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  source_id INTEGER NOT NULL REFERENCES graph_nodes(id) ON DELETE CASCADE,
  target_id INTEGER NOT NULL REFERENCES graph_nodes(id) ON DELETE CASCADE,
  label TEXT NOT NULL,
  weight REAL DEFAULT 1.0,
  contexts TEXT,                       -- JSON: строки-контексты упоминаний
  created_at TEXT,
  updated_at TEXT NOT NULL DEFAULT '', -- M2 (backfill из created_at)
  origin TEXT NOT NULL DEFAULT '',     -- M2
  deleted_at TEXT,                     -- M2
  UNIQUE (source_id, target_id, label)
);

CREATE TABLE dream_runs (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  started_at TEXT, finished_at TEXT,
  status TEXT, trigger TEXT, phase_log TEXT, stats TEXT
);

-- M2: состояние синхронизации (watermark на пира + идемпотентность импортов)
CREATE TABLE sync_state (
  peer TEXT PRIMARY KEY,               -- имя пира или '__imports' (журнал применённых)
  last_export_at TEXT,
  last_import_at TEXT,
  applied_bundles TEXT NOT NULL DEFAULT '[]'
);

-- M3 (v1.0-v1.2): Проектная изоляция и AST-индексация кода
CREATE TABLE projects (
  id TEXT PRIMARY KEY,                 -- project_id (slug)
  name TEXT NOT NULL,                  -- читаемое название проекта
  path TEXT NOT NULL,                  -- абсолютный путь к корню кодовой базы
  description TEXT,
  created_at TEXT NOT NULL,
  updated_at TEXT NOT NULL
);

CREATE TABLE project_files (
  project_id TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
  path TEXT NOT NULL,                  -- относительный путь к файлу внутри проекта
  sha256 TEXT NOT NULL,                -- хэш содержимого для инкрементального AST-скана
  mtime INTEGER NOT NULL,              -- unix timestamp изменения файла
  updated_at TEXT NOT NULL,
  PRIMARY KEY (project_id, path)
);

-- В таблицы memories, graph_nodes, graph_edges добавлена колонка:
-- project_id TEXT DEFAULT NULL (индексирована)

-- Полнотекстовый индекс: русский через trigram
CREATE VIRTUAL TABLE memories_fts USING fts5(
  content, content='memories', content_rowid='id', tokenize='trigram'
);
CREATE VIRTUAL TABLE chunks_fts USING fts5(
  text, content='chunks', content_rowid='id', tokenize='trigram'
);
-- + триггеры INSERT/UPDATE/DELETE
```

Индексы: `memories(category, importance DESC)`, `memories(project_id)`, `graph_nodes(label)`,
`graph_nodes(node_type)`, `graph_nodes(project_id)`, `graph_edges(source_id)`, `graph_edges(target_id)`.

## 3. Файловый workspace (`data/workspace/`)

Порт `MemoryStore` из OmnesBOT; отдельный git-репозиторий (не проекта):

```
workspace/
├── SOUL.md               # идентичность/характер (правится дримом)
├── USER.md               # факты о владельце
├── memory/
│   ├── MEMORY.md         # долгосрочная выжимка — входит в memory_context()
│   ├── history.jsonl     # консолидированные итоги сессий
│   ├── .cursor           # последний обработанный консолидатором ход
│   └── .dream_cursor     # последний обработанный дримом ход
└── daily/                # события по дням — пища автодрима/dream-extract
    └── YYYY-MM-DD.jsonl  # {"timestamp","user_text","assistant_text","meta"}
```

Workspace и daily-логи **не синхронизируются** — это локальные представления;
после мержа БД дрим каждой машины перегенерирует свои MD из общей памяти.

## 4. Контракт MCP-инструментов (25), Ресурсов и Промптов

Имена — snake_case с префиксом домена. Ответы компактные (лимит Hermes 50 000 байт;
длинное обрезается с `…[truncated]`). Ошибки — строка `[Error] …`, не исключение.
Плагин (Mode A) не экспонирует модели: `session_log`, `session_ingest` (автоматика)
и `memory_search`/`memory_context` (замещены prefetch-инъекцией).

| Инструмент | Аргументы | Возвращает |
|---|---|---|
| **Память** | | |
| `memory_save` | `content, key?, category?, importance?, source?, project_id?` | ключ, статус |
| `memory_search` | `query, limit?, mode?, project_id?` (hybrid/fts/vector) | топ-записи с score |
| `memory_update` | `key, content?, importance?, category?` | статус |
| `memory_forget` | `key` | статус (tombstone) |
| `memory_context` | `query?, max_tokens?, project_id?` | блок `<agent_memory>` |
| **Воркспейс** | | |
| `workspace_read` | `file` (memory/soul/user/history) | содержимое |
| `workspace_write` | `file, content, commit_message?` | статус (+git-коммит) |
| `session_log` | `user_text, assistant_text, source?` | статус + консолидация |
| `session_ingest` | `messages[{role,content}], source?, session_id?` | пары + дедуп по позиции |
| **Граф знаний** | | |
| `knowledge_extract` | `text \| file_path, max_chunks?, project_id?` | сущности/отношения/чанки |
| `graph_search` | `query, limit?, project_id?` | узлы+рёбра со скорингом |
| `graph_reason` | `query, project_id?` | `{answer, confidence, used_entities, steps}` |
| `graph_stats` | `project_id?` | счётчики графа |
| **Проектный AST-граф** | | |
| `project_init` | `id, name, path, description?` | регистрация проекта |
| `project_scan` | `id?, path?, force?` | инкрементальный AST-скан |
| `project_context` | `id?` | компактный контекст для системного промпта |
| `project_report` | `id?` | архитектурный дайджест + God Nodes |
| `project_graph_search` | `query, id?, mode?, limit?` | гибридный поиск по коду (hybrid/text/vector) |
| `project_impact` | `target, id?, max_depth?` | анализ радиуса изменений (Blast Radius), SCC, риск |
| **Дриминг** | | |
| `dream_run` | `background?` | id запуска |
| `dream_status` | — | состояние, гейты |
| `dream_log` | `limit?` | история dream-коммитов |
| `dream_restore` | `commit` | статус отката |
| **Сервис** | | |
| `omnes_stats` | — | счётчики хранилищ |
| `omnes_backup` | — | путь к бэкапу |

### Нативные MCP Resources:
- `project://current/overview` — архитектурный дайджест активного проекта.
- `project://current/god-nodes` — ключевые архитектурные узлы и точки сцепления.
- `project://current/schema` — схема базы данных проекта (SQL DDL).
- `memory://context` — выжимка долговременной памяти `MEMORY.md`.

### Нативные MCP Prompts:
- `explain_component` — детальный разбор класса/компонента по AST-графу.
- `plan_feature` — генерация архитектурного плана с оценкой Blast Radius.

**Память (автоматическая, Mode A):** каждый ход — плагин `sync_turn` →
`session_ingest` (полный префикс сессии; сервер пишет только хвост по дедупу) →
daily-лог; перед ходом плагин `prefetch` → `memory_context`/`memory_search` →
инъекция `<agent_memory>` (+ `recall_status` 🧠). Явное сохранение — `memory_save`.

**Поиск:** `memory_search(query)` → FTS5 (trigram) + cosine по BLOB → RRF(k=60) →
топ-K. Tombstones отфильтрованы на всех ветках.

**Знания:** `knowledge_extract` → чанки (3000/300, границы предложений) → LLM-JSON
→ валидация + инференс отношений (~44 шаблона) + фильтр мусора → upsert в граф
(дедуп `node_id`, val++) → эмбеддинг узлов → `graph_reason` → ретрив
(граф 1-hop + вектор + FTS) → LLM-ответ с confidence.

**Дриминг:** daily-логи накапливаются → автогейты ≥4ч/≥10 событий → фаза 1: LLM-анализ;
фаза 2: агентный цикл правки MD (≤10 итераций) → dream-extract: сущности из сессий
в общий граф → git auto-commit → `dream_restore` откатывает. Maintenance:
decay важности, purge слабых (tombstone), физическая чистка tombstones
(retention×2 — чтобы удаления успели уйти пирам).

**Синхронизация (ADR-9):** `sync export` — строки четырёх синхронизируемых таблиц
с `MAX(updated_at, deleted_at) >= watermark(пира)` → gzip-бандл (hex-эмбеддинги
внутри; origin нормализуется из ''). `sync import` — транзакция целиком: LWW
(`updated_at`, tie-break `priority` по origin), no-op для идентичных строк,
tombstones, идемпотентность `applied_bundles`, авто-бэкап перед новым бандлом.
Транспорт: scp (peer method=ssh) или manual. Полный гайд — `SYNC.md`.

## 6. Конфигурация (env, префикс `OB2H_`)

| Переменная | Дефолт | Назначение |
|---|---|---|
| `OB2H_DATA_DIR` | `<проект>/data` | БД + workspace + sync + lock |
| `OB2H_LLM_BASE_URL` | `https://api.deepseek.com/v1` | OpenAI-совместимый API |
| `OB2H_LLM_API_KEY` | — | **имя env-переменной** с ключом (индрекция; фолбэк — литерал) |
| `OB2H_LLM_MODEL` | `deepseek-v4-flash` | модель dream/extract/reason |
| `OB2H_EMBED_PROVIDER` | `local` | `local` (Candle, in-process) \| `api` \| `fake` (тесты) |
| `OB2H_EMBED_MODEL` | `paraphrase-multilingual-MiniLM-L12-v2` | для local; для api — имя модели |
| `OB2H_EMBED_BASE_URL` / `OB2H_EMBED_API_KEY` | — | для `api`-провайдера |
| `OB2H_CONTEXT_WINDOW` | `65536` | бюджет консолидатора |
| `OB2H_AUTODREAM_ENABLED` | `true` | фоновый дрим (+ after_dream синк) |
| `OB2H_DREAM_EXTRACT_ENABLED` | `true` | извлечение сущностей из сессий в граф |
| `OB2H_RETENTION_DAYS` | `30` | ротация daily-логов; tombstones ×2 |
| `OB2H_LOG_LEVEL` | `INFO` | логирование |

**Эмбеддинги — варианты:**

| Вариант | Качество (рус) | Зависимости | Когда использовать |
|---|---|---|---|
| `local` + MiniLM-L12-v2 (дефолт, 384d) | хорошее | ничего — чистый Rust/Candle, кэш `~/.cache/huggingface` | всегда; одинаковые векторы на всех машинах (важно для синка) |
| `api` + LM Studio / Ollama / любой OpenAI-совместимый | зависит от модели | внешний сервер | если локальная модель уже крутится; при смешивании провайдеров недостающие векторы пересчитываются на приёмнике |

**Синхронизация** настраивается не env, а `data/sync/peers.json`
(origin, priority, peers, after_dream) — см. `SYNC.md`.

## 7. Надёжность

- SQLite WAL + `foreign_keys=ON` + `busy_timeout=5000` (несколько процессов:
  плагин + mcp_servers + CLI); все записи — короткие транзакции.
- Курсоры консолидации/дрима — идемпотентность после любого сбоя; lock автодрима
  (stale 1ч) защищает от параллельных запусков.
- Бэкап: `VACUUM INTO` + workspace → `backups/`, ротация 14; дополнительно перед
  миграцией M2 и перед каждым новым синк-бандлом.
- Миграции аддитивные и даунгрейт-безопасные (новые колонки с DEFAULT; старый
  бинарник продолжает работать).
- Логи: `data/logs/ob2h.log`.

---

## Аддендум v1.3/v1.4 (2026-09-13) — что изменилось после v0.9

Этот раздел — дельта к тексту выше (базовые разделы описывают v0.9; детали —
`PLAN_v1.3.md`, `PLAN_v1.4.md`, `CHANGELOG.md`).

**Контракт:** 35 MCP-инструментов (было 25): + `memory_feedback` (№26), `ralph_start`/
`ralph_iteration`/`ralph_verdict`/`ralph_context`/`ralph_report`, `ast_diff`/`ast_history`
(№27–33), `memory_merge` (№34), `project_call_path` (№35, трек C). Аддитивные параметры:
`memory_search` — `related`, `mode=graph`; `memory_context` — `max_chars`, `author`;
`graph_search` — `mode=ppr`; `graph_reason` — `scope=docs|memory|all`; `project_graph_search`
— `mode=callers|callees`; `project_context` — `mode=repo_map`, `with_memory`. На read-only
инструментах проставлены MCP-аннотации (`readOnlyHint`), `memory_forget` — `destructiveHint`.

**v1.5 (2026-09-18):** контракт 35 → 36: + `project_scan_status` (№36) — статус фонового
AST-скана (job + сводка из БД); `project_scan` — опциональный `wait` (дефолт true, ожидание
до 45 с), скан больше не блокируется таймаутом MCP-клиента (`src/project/scanjob.rs`).

**Схема БД (миграции M5–M7):** `memories.trust`, `memories.last_feedback_at`, таблица
`memory_links` (kind: same_project|entity|category|manual + typed `contradicts|causes|
supersedes`, soft-delete `deleted_at`), Ralph-таблицы `ralph_runs`/`ralph_iterations`/
`ralph_findings`/`ast_changes` (вне синка, ADR-K6). Эмбеддинги — int8-формат v2
`[0x01][scale f32][i8 × dim]` (dual-read со старым f32; конвертация —
`ob2h db quantize-embeddings`).

**Обучающий контур:** `trust` (0..1) растёт от использования/feedback/ревизии, гасится
decay и дрим-вердиктами; `build_context` скорит `0.35*rel + 0.25*importance + 0.2*trust +
0.1*recency + 0.1*log1p(access)`, MMR λ=0.7, бюджет `OB2H_PREFETCH_MAX_CHARS` (8К).
Save-time дедуп (cos ≥ 0.98 — тихий UPDATE; 0.75–0.98 — `merge_candidate`), офлайн-
консолидация в дриме (merge|keep_both|contradicts|supersedes), compaction → `hmem-digest/*`.

**Поиск:** гибрид FTS5 trigram + cosine (RRF k=60) везде; PPR (Personalized PageRank,
`src/graph/pagerank.rs`) по памяти и графу знаний — dual-seed, edge-type-aware
(`OB2H_PPR_WEIGHTS`, `OB2H_PPR_DAMPING`); p95 и recall меряются golden set'ом
(`data/bench/golden.jsonl`, `ob2h bench`, история `data/bench/history.jsonl`,
ночной bench-гейт дрима с авто-откатом).

**Трек C (coding graph):** call-path/callers/callees/dead-code (`project_call_path`,
`ob2h project dead-code`), repo-map под token budget (`project_context mode=repo_map`),
edit-time blast radius (warn-only, `OB2H_EDIT_BLAST`), type-resolve с provenance
(EXTRACTED/RESOLVED/INFERRED), communities (label propagation), framework-рёбра
ROUTE/QUERIES_TABLE, связка memory↔code (`meta.code_symbols`).

**Синк v2:** дельта-бандлы по курсору, поле-уровневый merge с журналом
`sync/conflicts.jsonl` (+`OB2H_SYNC_KEEP_LOSERS` → `meta.conflict_versions`),
`ob2h sync verify` — см. `SYNC.md`.

## Аддендум v1.7 (2026-10-03) — словарь AST-сканера и реестр LangSpec

**Единый реестр языков/форматов** — `LANGS` в `src/project/ast.rs` (ADR-AST-2): единственный
whitelist для обходчика (`collect_files`), вотчера (`watcher::is_code_file`) и диспетчера
`parse_file`. Новый формат = запись в `LANGS` (name, matcher `Ext|FileName|Predicate`,
словари узлов/рёбер, `max_bytes`, тег `Parser`, фикстура) + `parse_*`-функция; тест
консистентности (`tests/test_ast_langs.rs`) покрывает автоматически. Единый `SKIP_DIRS`
исключает `.git/target/node_modules/dist/build/venv/.venv/vendor/data/logs/backups/__pycache__`.

**Словарь `node_type`:**
- код: `Module | Struct | Class | Interface | Trait | Enum | Function | Table | File`
- asm (Ф78, issue #3): `Function` (метки кода, MASM `PROC/ENDP`), `Macro`
  (`.macro`/`%macro`/`MACRO`), `Data` (метки data-секций, `.equ`/`EQU`/`%define`,
  `db/dw/dd/dq`-метки) — `Function` осознанно общий с прочими языками: кросс-языковой
  резолв `CALLS` через type-pass без специфики
- веб (Ф48): `Element` (el:), `CssClass` (cssclass:), `CssId` (cssid:), `CssVar` (cssvar:),
  `Stylesheet` (css:), цели `File` (file:)
- контракты (Ф49): `Service` (service:/svc:), `Endpoint` (endpoint:), `Schema` (schema:),
  `Route` (route:), `Field`; цели `ExternalPackage` (pkg:)
- IaC (Ф50): `Resource` (resource:), `DataSource`, `BaseImage` (image:), `EnvVar`, `Port`,
  `Volume`, `Network`, `K8sResource` (k8s:)
- манифесты/спец (Ф51–52): `ExternalPackage`, `Script`, `Notebook`, `Mapping`, `Variable`,
  `Output`
- авто-цели без префикса из `NODE_TYPE_BY_PREFIX`: `ExternalModule`

**Словарь `edge_label`:**
- кодовые: `IMPORTS | CALLS | DEFINES | IMPLEMENTS | INHERITS | DEPENDS_ON | FOREIGN_KEY_TO`
- эвристики Ф40.2: `ROUTE | QUERIES_TABLE` (INFERRED)
- v1.7 (ADR-AST-5, в `USAGE_EDGE_LABELS` не входят): `STYLES | BINDS_CLASS` (INFERRED,
  Ф48), `SERVES_ENDPOINT | QUERIES_FIELD | PROVIDES_RPC | USES_SCHEMA` (Ф49),
  `MOUNTS | BINDS_SELECTOR` (Ф50)

**PPR-веса (ADR-AST-5):** кодовые рёбра и метки v1.7 получают `PPR_UNKNOWN_WEIGHT` (0.5);
явные веса в `DEFAULT_PPR_WEIGHTS` — только по замерам (гейт ADR-13), opt-in через
`OB2H_PPR_WEIGHTS`. God Nodes: `ExternalPackage/BaseImage/CssClass` исключены из кандидатов;
repo-map включает только файлы кода (`Parser::is_code`).

---

## Аддендум v1.9.11 (2026-11-15) — Фазы 70–71: tree-sitter ядро и глубокий call graph

**Гибридный AST-движок (Ф70, фича `treesitter`).** Диспетчер `AstParserDispatcher`:
tree-sitter (Rust/Python/TS-TSX/Go/Dart) при поддержке языка, kill-switch
`OB2H_TREESITTER=0`, fallback на regex при доле ERROR-узлов > 10% (70.9) и для
генерированного кода (`*.g.dart`, `*.freezed.dart`, `*.pb.dart`, `*.pb.rs`,
`*.generated.ts` — только публичные сигнатуры через .scm-запросы, 70.15).
Боевой путь — `IncrementalParser` (LRU-64 деревьев, `Tree::edit` по
префикс/суффикс-диффу, 70.8). node_id зеркалят regex-схему `fn:|struct:|class:…`
— привязка памяти/рёбер стабильна при смене бэкенда. Качество зажато F1-гейтами
на исчерпывающих эталонах `tests/fixtures/ast_golden/` (symbol ≥ 0.95, call ≥ 0.90,
71.7) в `ob2h bench` (ADR-13).

**Глубокий call graph (Ф71).**
- *File-scope import table (71.4)*: `CallSite.qualifier` — резолв квалифицированных
  вызовов по импортам файла (`helpers::run()`, `mod.fn()`, `pkg.Func()`, алиасы,
  TS namespace), статика `Type::method()` по same-file типу, go-пакеты по каталогу.
  Receiver-переменная с единственным одноимённым символом файла — эвристика
  виртуального вызова (`provenance=HEURISTIC`, confidence 0.5). Квалифицированные
  рёбра — RESOLVED; неоднозначность не разрешается (AMBIGUOUS).
- *Тестовые узлы (71.2)*: `graph_nodes.kind_detail='test'` (детект 5 языков);
  исходящие CALLS дают обратную связь TESTED_BY.
- *Миграция M12 (71.3)*: схема v11→v12 — словарь provenance v2.0
  (EXTRACTED→SYNTAX, INFERRED→HEURISTIC), `graph_nodes.kind_detail/subtokens/bq_mask`,
  `file_blobs` (72b.5), sub-токеновая декомпозиция в FTS5 (73.9). Confidence рёбер:
  HEURISTIC 0.5 / RESOLVED 0.7 / SYNTAX 1.0.
- *Co-change (71.8)*: `git log --name-only` за 200 коммитов; пары файлов с ≥3
  совместными изменениями в коммитах ≤10 файлов — ребро `CO_CHANGES_WITH` между
  file-узлами (`provenance=GIT_HISTORY`, confidence = min(1.0, 0.5+0.1·(count−3)));
  идемпотентный upsert при каждом скане, переживает full-rescan (чистка только
  provenance='SYNTAX'). Пойманные связи подмешиваются в `project_impact` и U-PPR (73).
- *SFC (71.5)*: `.vue`/`.svelte` — гибрид `treesitter:sfc`: regex-мосты Ф48.3
  (STYLES/BINDS_CLASS/template-IMPORTS) + tree-sitter разбор `<script>`-блоков через
  TS-грамматику со смещением строк; дедуп по node_id.

**`project_impact` (71.6)**: аргумент `min_confidence` (0.0–1.0, дефолт 0.5 —
эвристики и co-change проходят; 0.7+ — только точные); в ответе — блок «🧪 Затронутые
тесты (TESTED_BY)»; пометки `[⏱ co-change]`/`[~ виртуальный вызов]` в дереве.
AST_EXTRACTOR_VERSION 46: первый скан после апгрейда — полный рескан проекта.

## Аддендум v2.0.0 (2026-11-15) — Фазы 72–77: Vector Spaces, U-PPR, Dream Reconcile и Lifecycle

- **Vector Spaces & Fingerprinting (Ф72, Ф72b, ADR-25):** таблица `vector_spaces`, `EmbeddingFingerprint` (модель + размерность + чанкер), ленивый `ob2h reindex --embeddings`, кэш `file_blobs` (BLAKE3), бинарное квантование (`src/vector/bq.rs`).
- **U-PPR & AST-скелет (Ф73, ADR-26):** взвешенный U-PPR с анти-голоданием, `subtokens` в FTS5, `max_tokens` + `apply_elbow_cutoff` в `graph_reason` и `memory_context`.
- **Dream Reconcile (Ф74, ADR-27, ADR-28):** `src/dream/conflicts.rs`, предфильтрация (`category` + Entity Overlap + `cosine > 0.82`), offline/online детектор, рёбра `SUPERSEDES`/`CONTRADICTS`, `knowledge_reconcile`, `DreamBudget`, откат при деградации bench.
- **Наблюдаемость и Ralph (Ф75):** `git_head_sha` свежесть findings, `tracing` spans (`embed`, `parse`, `vec`, `fts`, `ppr`, `dream`, `wal_checkpoint`) и вывод метрик в `omnes_stats`.
- **Lifecycle и упаковка (Ф76–77, ADR-29):** `src/cli/lifecycle.rs`, `dist-workspace.toml`, `ob2h migrate --dry-run`, `ob2h self uninstall`, `ob2h doctor --fix`.

## Аддендум v2.0.1 (2026-11-16) — Фаза 78/78b: AST-поддержка ассемблера (issue #3)

**Реестр (Ф78, regex-волна).** Две записи `LANGS`: `asm-gas` (`Ext(&["s"])` — матчер
нижнит регистр, покрывает и препроцессорный `.S`) и `asm-intel` (`Ext(&["asm"])`).
Диалект (GAS AT&T / GAS Intel / NASM / MASM) — **сниффингом контента**
(`asm_dialect`, первые ~256 строк, токен-признаки: `%define`/`section`/`global` →
NASM; `PROC`/`ENDP`/`SEGMENT`/`.MODEL` → MASM; `.intel_syntax` → GAS Intel), не
расширением. Экстрактор `Parser::Asm` — один линейный проход: секции → состояние
код/данные; метки → `fn:`/`data:`; `PROC/ENDP` (MASM, line_end из `ENDP`);
макросы трёх диалектов → `macro:`; `.equ`/`EQU`/`%define` и `db/dw/…`-метки (NASM/
MASM — в GAS `call qword ptr` иначе миспарсится) → `Data`; `#include`/`%include`/
`INCLUDE`/`.include` → `IMPORTS`+`ImportRef`; entry-метки (`.globl`/`global`/
`PUBLIC`) → «(entry)» в description. Skip-листы: `ASM_LABEL_SKIP` (`.L*`, `@`,
`__x86.get_pc_thunk.*`), `ASM_LABEL_SKIP_SUFFIXES` (`.cold/.plt/.got/.part`),
`ASM_REG_SKIP` (x86-64/AArch64/RISC-V); косвенные (`*`/`[`/`%`-операнды) — не
call_sites; `@PLT`/`@GOT`-суффиксы снимаются. `max_bytes = DEFAULT_CAP_BYTES`
(ADR-AST-4: дизасм-дампы не должны раздувать граф).

**Кросс-языковые CALLS.** C/C++ получил сбор call_sites (T-78.9 — без него цепочки
C → asm не существовали вовсе: определения — col 0, тела — с отступом, ключевые
слова в `C_CALL_SKIP`). Мост C → asm — линкерная семантика: bare-вызов из
C-источника резолвится в **единственный** asm-кандидат по имени
(`typepass:asm-bridge:`, RESOLVED; несколько кандидатов — AMBIGUOUS, ребро не
выдумывается). Отклонение от спеки: Function-заглушки для ненайденных целей не
создаются — как у прочих языков, резолв только в существующие узлы.

**Tree-sitter-волна (Ф78b, фича `treesitter`).** Грамматика `tree-sitter-asm` 0.24
(RubixDev, generic) — только для GAS-диалекта: диспетчер снифает диалект до выбора
бэкенда, NASM/MASM-контент остаётся на regex (грамматик нет на crates.io). Спайк
T-78b.1 зафиксировал CST kind'ы: `program → meta (meta_ident+ident/reg/word/string)
| label (ident+«:») | instruction (word-опкод+операнды) | ERROR`; хвост
`.equ X, v` грамматика не принимает (ERROR ~1–2% — в пороге fallback 70.9).
`ts::map_asm` зеркалит node_id regex-пути (паритет проверен тестом), инкрементальный
LRU (70.8), ERROR-fallback (70.9) и kill-switch `OB2H_TREESITTER=0` — переиспользованы
диспетчером. Качество — F1-гейты 70.11/71.7 против эталона `asm-gas`
(`tests/fixtures/ast_golden/{asm-gas,asm-nasm,asm-masm}/`, symbol/call ≥ 0.95/0.90);
эталоны вшиты (`load_embedded`, 8 языков).

**Границы.** Не-цели (proposal): CFG-рёбра переходов (`jmp`/`jcc`/`b`), дизасм
бинарников, разрешение косвенных вызовов, generated-stub маски для `.s`.

## Аддендум v2.1.0 (2026-12-11) — Фазы 79–83: Omnes Improvements

- **Миграция M14 (`SCHEMA_VERSION = 14`, `src/db/schema.rs`):** строго аддитивные nullable-колонки `graph_edges.meta TEXT` (массив `also_seen` при коллизиях рёбер разных рангов `SYNTAX > RESOLVED > HEURISTIC > GIT_HISTORY`) и `graph_nodes.meta TEXT` (семантические метаданные `rationale`/`author`/`source_url`).
- **AST-обогащение и фиксы резолвера (`AST_EXTRACTOR_VERSION = 47`, Ф79–80):**
  - `parse_html` — `blank_html_comments` с сохранением байтовых офсетов и `\n` + `safe_byte_index` (P0-6 для HTML/Blade с кириллицей);
  - `Rationale`-узлы (`// WHY:`, `# WHY:`, `// SAFETY:`, `// INVARIANT:`, `ADR-\d+` → `EXPLAINS`), вынесены вне `SYMBOL_TYPES`/`USAGE_EDGE_LABELS` (ADR-AST-5), отображаются в `project_impact`, `project_pr_impact` и `ralph_context`;
  - Same-ID Semantic Shrink Guard в `src/project/mod.rs` (инкрементальный DELETE трогает только не-семантические `SYNTAX`-узлы, коллизия ID → `:ast`, падение числа семантических узлов без `force` откатывает транзакцию);
  - YAML/JSON/TOML data-config guard в `resolve_calls`, Python lexical shadowing (`def`/`lambda`/nested `def`) в `ts::walk_python`, единый `OB2H_AST_MAX_FILE_BYTES` (дефолт 2 МБ).
- **Контракт MCP 57 → 59 инструментов (Ф81):**
  - `doc_section(path, heading, id?)` (`readOnlyHint: true`): живое чтение Markdown-секции с диска (YAML frontmatter, CommonMark fences, path confinement, `redact_for_capture`);
  - `project_pr_impact(id?, base_ref, head_ref?, min_confidence?, format?)` (`readOnlyHint: true`): `git diff --name-only`, агрегация `analyze_impact`, `TESTED_BY`, двунаправленный поиск забытых `CO_CHANGES_WITH`, `Rationale`, `format=mermaid`;
  - `project_call_path(..., format="mermaid")` — валидный `flowchart LR`.
- **Bench, `bench_gate` и `PprWeightsConfig` (Ф82):**
  - 24 multi-hop кейса в `tests/fixtures/graph_golden.jsonl` (`MAX_HOPS = 3`, двунаправленные `CO_CHANGES_WITH`/`EXPLAINS` в PPR, быстрый `.git`-guard в `git_dirty_files`); секции `graph_golden` и `optimize.composite_score` в `ob2h bench --mode all --json`;
  - `OB2H_BENCH_GATE` включён по умолчанию при наличии `data_dir/bench/golden.jsonl` (`0`/`false` — kill-switch), ретрай `15 → 8` на таймауте (`timeout ≠ rollback`);
  - `PprWeightsConfig` (TOML/JSON через `OB2H_PPR_WEIGHTS_FILE`, `docs/ppr_weights.example.toml`).
- **Ralph, Timeline, Post-Compaction, Guards & Skills CI (Ф79, Ф83):**
  - `<critical_invariants>` (1 строка ≤ 240 симв.) в `ralph_context(mode="lite"|"full")` и `findings[].kind="doubt_review"` (ADR-K4 нетронут);
  - clean-room `after_ms`/`next_after_ms` в `memory_timeline` и `post_compact=true` в `memory_context`;
  - fail-open Graph-First Guard (`plugins/ob2h/hooks/`, `plugin/dsh-ob2h/lib/guard.js`, `plugin/ob2h/__init__.py`);
  - `skills/ob2h-mcp-v2-guard/` + CI-валидатор `scripts/skills-ci/` в `.github/workflows/ci.yml`.
