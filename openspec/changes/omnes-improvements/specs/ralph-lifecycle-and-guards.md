# Specs: Ralph Layer, Timeline, Post-Compaction & Harness Guards (Фаза 83)

## S-83.1 · `ralph_context(mode="lite")` критические инварианты и `doubt_review`

- **GIVEN** проект в `ob2h` имеет `Rationale`-узлы (в т.ч. `// SAFETY:`, `// INVARIANT:`, `ADR-*`) и/или `ralph_findings` с `kind = "constraint"` или метаданными `CARVE_OUT`,
- **WHEN** агент вызывает `ralph_context(run_id, task_id, mode="lite")`,
- **THEN** помимо `<spec_task>`, `<negative_experience>` и `<reuse_candidates>` в пакет включается компактный 1-строчный блок `<critical_invariants>` (бюджет ≤ 240 символов, строго 1 строка), сохраняющий ключевые архитектурные и security-ограничения.

- **GIVEN** свежий контекст adversarial-ревью (`doubt-driven-development`) выявил замечание при зелёных тестах,
- **WHEN** вызывается `ralph_iteration(..., findings=[{"kind": "doubt_review", "content": "...", "symbols": [...]}])`,
- **THEN**:
  1. `add_finding` принимает `kind = "doubt_review"` (список `KINDS` расширен до 6: `hypothesis | gotcha | decision | constraint | deferred | doubt_review`);
  2. `auto_verdict(tests_summary)` **не меняется** (ADR-K4): вердикт итерации по-прежнему зависит исключительно от `tests_summary`, а `doubt_review` фиксируется как finding и попадает в отчёт/память итерации.

## S-83.2 · Epoch-ms курсор (`after_ms`) в `memory_timeline` (clean-room)

- **GIVEN** daily-логи, объединённые после синхронизации `pc ↔ vps` (где порядковый индекс `seq` плавает при вставке удалённых записей),
- **WHEN** агент вызывает `memory_timeline(after_ms=<epoch_ms>, limit?)`,
- **THEN**:
  1. Все записи с валидным RFC3339 `timestamp` конвертируются в UTC epoch-ms (`ts_ms`) и детерминированно сортируются по `(ts_ms, source_ref)`;
  2. Возвращаются записи строго с `ts_ms > after_ms` (до `limit`, дефолт 10, макс 50) + строка-курсор `next_after_ms=<max_ts_ms>` для следующей страницы;
  3. Вставка старых записей из другого хоста (`ts_ms <= after_ms`) не смещает пагинацию вперёд;
  4. Прежние параметры `anchor`, `before`, `after` работают обратно совместимо без изменений.

## S-83.3 · Детерминированный режим `post_compact=true` в `memory_context` (clean-room)

- **GIVEN** сессия прошла компактификацию контекста, и агент/плагин вызывает `memory_context(query?, project_id?, max_chars?, post_compact=true)`,
- **WHEN** `post_compact == true`,
- **THEN**:
  1. Режим работает **100% детерминированно без единого вызова LLM** (clean-room алгоритм budgeted greedy selection);
  2. Кандидаты собираются из:
     - `gotcha`/`error`-уроков и памяти (базовый приоритет `900`),
     - `decision`-записей памяти (приоритет `500`),
     - pinned-слотов проекта (`slots`, приоритет `400`),
     - прочих релевантных записей памяти (приоритет `200`);
  3. Для каждого кандидата применяется экспоненциальное затухание по давности (`exp(-age_days / half_life)` с учётом `importance`);
  4. Жадная упаковка **целых строк без обрезки посередине** в бюджет `max_chars` (дефолт 2048): если целая строка не помещается в остаток бюджета, вместо обрезки добавляется компактный указатель-фолбэк `- [ptr] key=<key> (<category>)` (при резерве `POINTER_MIN` байт);
  5. При `post_compact == false` (дефолт) работает прежний `build_context` без изменений.

## S-83.4 · PreToolUse Graph-First Guard в плагинах харнессов

- **GIVEN** подключённый плагин `plugins/ob2h/` (Claude Code / ZCode hooks) или `plugin/dsh-ob2h/` / `plugin/ob2h/`,
- **WHEN** агент вызывает `Grep` или `Read` по файлу внутри проиндексированного в `ob2h` проекта, и за последние 30 минут не было ни одного вызова `project_graph_search` / `project_context(mode="repo_map")`,
- **THEN**:
  1. В режиме по умолчанию (soft-nudge): возвращается короткая подсказка (1–2 строки) сориентироваться через `project_context(repo_map)` / `project_graph_search`, не блокируя инструмент; число подсказок ограничено капом `OB2H_GUARD_NUDGE_CAP` (дефолт `5`);
  2. На событии `SessionStart` (`compact`) счётчик nudges и флаг строгого отказа сбрасываются;
  3. При `OB2H_GUARD_STRICT=1`: допускается ровно **1 вежливый отказ на сессию** до первого вызова графового инструмента;
  4. Guard **никогда не срабатывает** на файлах вне корня индексированного проекта, при устаревшем графе (`needs_update`) или при ошибке чтения состояния (строго fail-open).

## S-83.5 · Guardrail-скилл `ob2h-mcp-v2-guard` и CI-валидация `skills/*`

- **GIVEN** каталог `skills/` репозитория `ob2h` (20 существующих харнесс-скиллов + новый `skills/ob2h-mcp-v2-guard/` с `references/migration.md` + отобранные инженерные скиллы при необходимости),
- **WHEN** запускается `node scripts/skills-ci/validate-skills.js` и Tier-2 collision check (`run-evals.js --collisions`),
- **THEN**:
  1. Все 20+ `skills/*/SKILL.md` проходят Tier-1 проверку frontmatter (`name` == dir, kebab-case, `description` <= 1024 символов, положительный триггер);
  2. Инженерные/guardrail-скиллы (`ob2h-mcp-v2-guard` и др.) дополнительно проходят строгую проверку 6 секций (`Overview`, `When to Use`, `Process`, `Common Rationalizations`, `Red Flags`, `Verification`);
  3. Попарное косинусное сходство описаний всех скиллов в `skills/*` строго `< 0.75` (0 коллизий уровня ERROR);
  4. `ob2h-mcp-v2-guard/SKILL.md` и `references/migration.md` отражают актуальный контракт **59 MCP-инструментов** (`doc_section`, `project_pr_impact`, `after_ms`, `post_compact`, `format=mermaid`, `scope`, `max_tokens`, `min_confidence`, Mute Node `node_id`);
  5. Проверка встроена в `.github/workflows/ci.yml` (или отдельный job).
