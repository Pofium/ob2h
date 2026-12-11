# Specs: Bugfix P0-6, AST Enrichment & Additive MCP Tools (Фазы 79–81)

## S-79.1 · HTML/Blade-шаблоны с кириллицей (P0-6)

- **GIVEN** HTML или Laravel Blade-файл, содержащий многобайтовую кириллицу и HTML-комментарии (`<p>Привет</p><!-- кириллический комментарий --><div id="элемент">тест</div>`),
- **WHEN** выполняется `AstCodeExtractor::parse_html` или полный фоновый `project_scan` (`ScanJobManager`),
- **THEN** парсинг не паникует (`byte index is not a char boundary` невозможен), вычисляется корректный номер строки элемента (с сохранением `\n` внутри комментариев), создаётся узел `el:<rel>#элемент`, а фоновый скан завершается `ScanJobStatus::Done`.

## S-80.1 · Rationale & Doc-Ref узлы

- **GIVEN** исходный файл (Rust, TS/JS, Python, Go, Dart — через tree-sitter CST и через regex-фолбэк), содержащий комментарий с маркером `// WHY:`, `# WHY:`, `// SAFETY:`, `// INVARIANT:` или ссылкой `ADR-\d+` непосредственно перед объявлением функции/структуры/класса/метода (или на уровне файла),
- **WHEN** выполняется `project_scan`,
- **THEN** в графе создаётся узел `node_type = "Rationale"` с `node_id = "rationale:{rel}:{line}"`, `provenance = "SYNTAX"`, текстом обоснования в `description` и ребром `EXPLAINS` (`provenance = "SYNTAX"`, `confidence = 1.0`) к ближайшему следующему символу файла (или к `file:{rel}`, если дальше символов нет).
- **AND** узлы `Rationale` и рёбра `EXPLAINS` **не** попадают в `SYMBOL_TYPES` и `USAGE_EDGE_LABELS` (не искажают `dead-code` и `project_call_path`).
- **AND** при вызове `project_impact(symbol_or_path)` и `ralph_context` для задетых символов отображается блок обоснований (`Rationale`) с текстом комментария и ссылкой `file:line`.

## S-80.2 · Collision-Preserving `also_seen` и Same-ID Semantic Shrink Guard

- **GIVEN** в БД `graph_edges` существует ребро `(source_id, target_id, label)` с `provenance = "HEURISTIC"` (`confidence = 0.5`),
- **WHEN** повторный скан/резолв порождает то же ребро с более высоким рангом (`SYNTAX > RESOLVED > HEURISTIC > GIT_HISTORY`),
- **THEN** активные поля ребра обновляются победителем, а прежнее происхождение `{provenance, confidence, context}` сохраняется в массиве `also_seen` JSON-колонки `graph_edges.meta` (без дубликатов); при приходе ребра с более низким рангом активные поля **не** понижаются, а проигравший добавляется в `also_seen`.

- **GIVEN** в БД `graph_nodes` существует семантический узел (`provenance IN ('manual', 'llm')` или `meta` содержит `rationale`/`author`/`source_url`) с тем же `node_id` или `file_path`, что и результат AST-скана,
- **WHEN** выполняется полный или инкрементальный `project_scan` без `--force`,
- **THEN**:
  1. Инкрементальное удаление по `file_path` удаляет **только** `provenance = 'SYNTAX'`, не трогая семантические узлы файла;
  2. При коллизии `node_id` с существующим семантическим узлом AST-запись получает детерминированный суффикс `:ast`, а исходный семантический узел остаётся нетронутым;
  3. Если до транзакции проект имел `S > 0` семантических узлов, а после транзакции их число необъяснимо падает (loss > 0 без флага `force`), запись отклоняется с диагностической ошибкой (shrink guard) и откат транзакции сохраняет 100% семантических узлов.

## S-80.3 · Фиксы резолвера (YAML guard, Python shadowing, File Size Cap)

- **GIVEN** в проекте есть `docker-compose.yml` или `openapi.yaml` (содержащий `components.schemas.User` или ключ `command:`) и кодовый файл, вызывающий `User()` / `command()`,
- **WHEN** выполняется `resolve_calls`,
- **THEN** узлы, объявленные в YAML/JSON/TOML data/config файлах (`.yml`, `.yaml`, `.json`, `.toml`), никогда не становятся целью `CALLS`-ребра.

- **GIVEN** Python-файл содержит `def outer(helper): return helper()` или `f = lambda helper: helper()`, или вложенный `def helper(): ...` при наличии глобальной функции `helper` в другом импортированном модуле,
- **WHEN** выполняется `ts::map_python` + `resolve_calls`,
- **THEN** вызов затенённого локального имени `helper()` внутри области видимости `lambda` / параметра / вложенного `def` не порождает ложного межфайлового ребра `CALLS` к внешней функции `helper`.

- **GIVEN** файл любого языка (включая Rust/Python/TS/Go/Dart, ранее имевшие `NO_CAP`) превышает `OB2H_AST_MAX_FILE_BYTES` (по умолчанию `2_097_152` байт; `0` отключает лимит),
- **WHEN** выполняется `scan_directory_with_cache`,
- **THEN** файл трекается по SHA-256 в `project_files`, логируется warning и пропускается без парсинга (защита от OOM/зависаний на монолитах).

## S-81.1 · MCP-инструмент `doc_section(path, heading, id?)`

- **GIVEN** Markdown-файл внутри корня зарегистрированного проекта с YAML frontmatter (`---`), заголовками уровней `#..######` и fenced code blocks (```` ``` ```` / `~~~`), внутри которых могут встречаться строки вида `## Fake Heading`,
- **WHEN** агент вызывает `doc_section(path, heading, id?)`,
- **THEN**:
  1. Путь проверяется на confinement внутри `project.root_path` (canonicalize + `starts_with`; попытка `../` возвращает контрактную строку `[Error] ...`);
  2. Секция читается **на лету с диска** от первого совпавшего заголовка до следующего заголовка того же или более высокого уровня (игнорируя `#` внутри fenced code blocks и frontmatter);
  3. Тело секции прогоняется через `crate::lifecycle::redact::redact_for_capture(&db, &body)` перед возвратом;
  4. В SQLite тело секции не сохраняется; при отсутствии заголовка возвращается `[Error]` со списком доступных заголовков файла (подсказка).

## S-81.2 · MCP-инструмент `project_pr_impact(id?, base_ref, head_ref?, min_confidence?, format?)`

- **GIVEN** git-репозиторий проекта с диффом `git diff --name-only <base_ref>..<head_ref>` (дефолт `head_ref = "HEAD"`),
- **WHEN** агент вызывает `project_pr_impact`,
- **THEN** инструмент:
  1. Валидирует `base_ref`/`head_ref` (запрет аргумент-инъекций вроде `--...`, допустимы только git-ref символы);
  2. Извлекает все символы изменённых файлов из `graph_nodes` и агрегирует `GraphAnalytics::analyze_impact` с порогом `min_confidence` (дефолт `0.5`);
  3. Возвращает единый компактный отчёт: затронутые файлы/символы (дедуп, уровень риска), список обязательных тестов (`TESTED_BY`), **забытые парные файлы** (`CO_CHANGES_WITH`, которых нет в diff!), и связанные `Rationale`-узлы;
  4. При `format = "mermaid"` добавляет валидный блок ```` ```mermaid\nflowchart LR\n...``` ```` с экранированными метками узлов.

## S-81.3 · Флаг `format=mermaid` в `project_call_path`

- **GIVEN** существующий вызов `project_call_path(from_symbol, to_symbol?, mode?, depth?, format?)`,
- **WHEN** передан `format = "mermaid"`,
- **THEN** ответ рендерится как валидный Mermaid `flowchart LR` (цепочка `A -->|CALLS| B` или дерево callers/callees с экранированием спецсимволов в метках `["..."]`); без параметра (`format = "markdown"` по умолчанию) прежний формат ответа сохраняется байт-в-байт.
