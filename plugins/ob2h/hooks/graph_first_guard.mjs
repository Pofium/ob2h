/**
 * Ф83.4 (omnes-improvements, S6): PreToolUse Graph-First Guard для Claude Code / ZCode.
 *
 * Ноль внешних зависимостей (только node:*), строго fail-open: любая ошибка
 * чтения/записи состояния или парсинга завершается кодом 0 без блокировки.
 *
 * Правила:
 * - Окно ориентирования по графу: 30 минут с последнего вызова project_* (repo_map/graph_search/...).
 * - Soft-nudge по умолчанию (не блокирует Read/Grep), кап OB2H_GUARD_NUDGE_CAP (дефолт 5).
 * - Сброс счётчика и strict-флага на событии SessionStart (compact).
 * - Опциональный OB2H_GUARD_STRICT=1: ровно 1 вежливый отказ на сессию до вызова графа.
 * - Никогда не срабатывает на файлах вне корня проиндексированного проекта или при needs_update.
 */

import { existsSync, mkdirSync, readFileSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { isAbsolute, join, resolve } from 'node:path'
import { fileURLToPath } from 'node:url'

export const DEFAULT_WINDOW_MS = 30 * 60 * 1000
export const DEFAULT_NUDGE_CAP = 5
export const DEFAULT_STALE_MS = 7 * 24 * 60 * 60 * 1000

export const READ_GREP_TOOLS = new Set(['Read', 'Grep', 'read_file', 'grep_search'])

const GRAPH_TOOL_RE =
  /(?:^|__)project_(?:graph_search|context|report|impact|pr_impact|call_path)$/i

const NUDGE_MESSAGE =
  '[ob2h graph-first] Проект проиндексирован в ob2h: сначала сориентируйся через ' +
  'project_context(mode="repo_map") или project_graph_search — это точнее и дешевле слепого Read/Grep.'

const STRICT_DENY_MESSAGE =
  '[ob2h graph-first] Сначала проверь архитектуру через project_context(mode="repo_map") ' +
  'или project_graph_search (единоразовая подсказка на сессию; повторный Read/Grep пройдёт без блокировки).'

/** Нормализовать путь для регистронезависимого сравнения префиксов на Windows и POSIX. */
export function normalizePath(p) {
  if (!p || typeof p !== 'string') return ''
  let s = p.trim()
  if (s.startsWith('\\\\?\\') || s.startsWith('//?/')) {
    s = s.slice(4)
  }
  s = s.replace(/\\/g, '/').replace(/\/+$/, '')
  if (process.platform === 'win32' || /^[A-Za-z]:\//.test(s)) {
    s = s.toLowerCase()
  }
  return s
}

/** Проверить, лежит ли целевой файл внутри корня проекта (с защитой от префиксных коллизий). */
export function isPathWithinRoot(targetPath, projectRoot) {
  const root = normalizePath(projectRoot)
  if (!root || !targetPath || typeof targetPath !== 'string') return false
  const candidate = isAbsolute(targetPath) ? targetPath : resolve(projectRoot, targetPath)
  const norm = normalizePath(candidate)
  return norm === root || norm.startsWith(`${root}/`)
}

/** Проверить устаревание графа по флагу needs_update или возрасту last_scanned_at. */
export function isGraphStale(projectInfo, nowMs = Date.now(), staleMs = DEFAULT_STALE_MS) {
  if (!projectInfo) return true
  if (projectInfo.needs_update === true || projectInfo.needsUpdate === true) return true
  if (projectInfo.last_scanned_at) {
    const parsed = Date.parse(projectInfo.last_scanned_at)
    if (!Number.isFinite(parsed) || nowMs - parsed > staleMs) {
      return true
    }
  }
  return false
}

export function createDefaultState() {
  return {
    lastGraphCallMs: 0,
    nudges: 0,
    strictDenied: false,
  }
}

export function isGraphTool(toolName) {
  return typeof toolName === 'string' && GRAPH_TOOL_RE.test(toolName.trim())
}

function parseCap(env) {
  const raw = Number.parseInt(String(env.OB2H_GUARD_NUDGE_CAP ?? ''), 10)
  if (Number.isFinite(raw) && raw >= 0) return raw
  return DEFAULT_NUDGE_CAP
}

function isStrict(env) {
  const v = String(env.OB2H_GUARD_STRICT ?? '').trim().toLowerCase()
  return v === '1' || v === 'true' || v === 'on'
}

function extractTargetPath(toolInput, cwd) {
  if (!toolInput || typeof toolInput !== 'object') return ''
  const p =
    toolInput.file_path ??
    toolInput.filePath ??
    toolInput.path ??
    toolInput.directory ??
    ''
  if (typeof p === 'string' && p.trim()) return p.trim()
  return typeof cwd === 'string' ? cwd : ''
}

/**
 * Чистая функция обработки события хука (тестируется без subprocess и ФС).
 *
 * @param {object} event — payload хука (`hook_event_name`, `tool_name`, `tool_input`, `source`, `cwd`)
 * @param {object} state — текущее состояние сессии (мутируется копией и возвращается)
 * @param {object} [opts]
 * @param {Array<{root_path: string, last_scanned_at?: string, needs_update?: boolean}>} [opts.projects]
 * @param {Record<string, string|undefined>} [opts.env]
 * @param {number} [opts.nowMs]
 * @returns {{ state: object, output: object }}
 */
export function evaluateHookEvent(event, state, opts = {}) {
  const nextState = { ...createDefaultState(), ...(state || {}) }
  const env = opts.env ?? process.env
  const nowMs = opts.nowMs ?? Date.now()
  const projects = Array.isArray(opts.projects) ? opts.projects : []

  if (!event || typeof event !== 'object') {
    return { state: nextState, output: {} }
  }

  const hookEvent = String(event.hook_event_name ?? event.event ?? '')
  const toolName = String(event.tool_name ?? event.tool ?? '')

  // 1. Сброс после компактификации контекста
  if (hookEvent === 'SessionStart') {
    const src = String(event.source ?? event.matcher ?? '').toLowerCase()
    if (!src || src === 'compact') {
      return { state: createDefaultState(), output: {} }
    }
    return { state: nextState, output: {} }
  }

  // 2. Успешное ориентирование по графу обновляет 30-минутное окно и сбрасывает strict-отказ
  if (hookEvent === 'PostToolUse' && isGraphTool(toolName)) {
    nextState.lastGraphCallMs = nowMs
    nextState.strictDenied = false
    return { state: nextState, output: {} }
  }

  // 3. PreToolUse для Read/Grep
  if (hookEvent !== 'PreToolUse' || !READ_GREP_TOOLS.has(toolName)) {
    return { state: nextState, output: {} }
  }

  const targetPath = extractTargetPath(event.tool_input, event.cwd)
  if (!targetPath) {
    return { state: nextState, output: {} }
  }

  // Найти проиндексированный проект, владеющий файлом (внешние файлы пропускаются!)
  const matchedProject = projects.find(
    (proj) => proj && proj.root_path && isPathWithinRoot(targetPath, proj.root_path),
  )
  if (!matchedProject) {
    return { state: nextState, output: {} }
  }

  // Устаревший граф (needs_update) — никогда не мешаем работе
  if (isGraphStale(matchedProject, nowMs)) {
    return { state: nextState, output: {} }
  }

  // Недавно уже вызывался графовый инструмент (окно 30 мин)
  if (nextState.lastGraphCallMs > 0 && nowMs - nextState.lastGraphCallMs <= DEFAULT_WINDOW_MS) {
    return { state: nextState, output: {} }
  }

  // Опциональный строгий режим: ровно 1 вежливый отказ на сессию
  if (isStrict(env) && !nextState.strictDenied) {
    nextState.strictDenied = true
    return {
      state: nextState,
      output: {
        hookSpecificOutput: {
          hookEventName: 'PreToolUse',
          permissionDecision: 'deny',
          permissionDecisionReason: STRICT_DENY_MESSAGE,
        },
      },
    }
  }

  // Мягкий nudge с жёстким капом OB2H_GUARD_NUDGE_CAP (дефолт 5)
  const cap = parseCap(env)
  if (nextState.nudges >= cap) {
    return { state: nextState, output: {} }
  }
  nextState.nudges += 1
  return {
    state: nextState,
    output: {
      hookSpecificOutput: {
        hookEventName: 'PreToolUse',
        additionalContext: NUDGE_MESSAGE,
      },
    },
  }
}

/**
 * Прочитать список проиндексированных проектов: из env OB2H_GUARD_PROJECT_ROOTS
 * либо read-only через встроенный node:sqlite (Node 22+) из OB2H_DATA_DIR/ob2h.db.
 * Всегда fail-open.
 */
async function discoverIndexedProjects(env) {
  const out = []
  const envRoots = env.OB2H_GUARD_PROJECT_ROOTS || env.OB2H_GUARD_PROJECT_ROOT || ''
  if (envRoots.trim()) {
    const sep = envRoots.includes(';') ? ';' : ':'
    for (const r of envRoots.split(sep)) {
      const t = r.trim()
      if (t) out.push({ root_path: t, needs_update: false })
    }
    return out
  }

  const dataDir = env.OB2H_DATA_DIR || ''
  if (!dataDir) return out
  const dbPath = join(dataDir, 'ob2h.db')
  if (!existsSync(dbPath)) return out

  try {
    const mod = await import('node:sqlite')
    if (typeof mod?.DatabaseSync !== 'function') return out
    const db = new mod.DatabaseSync(dbPath, { readOnly: true })
    try {
      const rows = db
        .prepare('SELECT root_path, last_scanned_at FROM projects WHERE root_path IS NOT NULL')
        .all()
      for (const row of rows) {
        if (row?.root_path) {
          out.push({
            root_path: String(row.root_path),
            last_scanned_at: row.last_scanned_at ? String(row.last_scanned_at) : null,
            needs_update: !row.last_scanned_at,
          })
        }
      }
    } finally {
      db.close()
    }
  } catch {
    // fail-open: старая Node без node:sqlite или залоченная БД — просто пропускаем
  }
  return out
}

function stateFilePath(sessionId, env) {
  const safe = String(sessionId || 'default').replace(/[^A-Za-z0-9._-]/g, '_').slice(0, 64)
  const dir = env.OB2H_GUARD_STATE_DIR || join(tmpdir(), 'ob2h-guard')
  return { dir, file: join(dir, `${safe}.json`) }
}

function readState(sessionId, env) {
  try {
    const { file } = stateFilePath(sessionId, env)
    if (!existsSync(file)) return createDefaultState()
    const raw = JSON.parse(readFileSync(file, 'utf8'))
    return { ...createDefaultState(), ...raw }
  } catch {
    return createDefaultState()
  }
}

function writeState(sessionId, state, env) {
  try {
    const { dir, file } = stateFilePath(sessionId, env)
    mkdirSync(dir, { recursive: true })
    writeFileSync(file, JSON.stringify(state), 'utf8')
  } catch {
    // fail-open
  }
}

async function runCli() {
  try {
    const chunks = []
    for await (const chunk of process.stdin) {
      chunks.push(chunk)
    }
    const raw = Buffer.concat(chunks).toString('utf8').trim()
    if (!raw) {
      process.stdout.write('{}\n')
      return
    }
    const event = JSON.parse(raw)
    const sessionId = event.session_id ?? event.sessionId ?? 'default'
    const state = readState(sessionId, process.env)
    const projects = await discoverIndexedProjects(process.env)
    const { state: nextState, output } = evaluateHookEvent(event, state, {
      projects,
      env: process.env,
    })
    writeState(sessionId, nextState, process.env)
    process.stdout.write(`${JSON.stringify(output)}\n`)
  } catch {
    // Строгий fail-open: хук никогда не должен ронять или блокировать работу агента
    process.stdout.write('{}\n')
  }
}

const isMain =
  process.argv[1] &&
  normalizePath(fileURLToPath(import.meta.url)) === normalizePath(resolve(process.argv[1]))

if (isMain) {
  void runCli()
}
