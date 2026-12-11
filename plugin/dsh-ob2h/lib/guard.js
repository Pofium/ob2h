/**
 * Ф83.4 (omnes-improvements, S6): Graph-First Guard для cordis-плагина DSH (`plugin/dsh-ob2h`).
 *
 * Ноль внешних зависимостей (только `node:*`), строго fail-open.
 * Отслеживает per-session состояние ориентирования по графу (окно 30 минут),
 * ограничивает мягкие подсказки капом `OB2H_GUARD_NUDGE_CAP` (дефолт 5),
 * сбрасывается после компактификации контекста, поддерживает опциональный
 * `OB2H_GUARD_STRICT=1` (1 вежливый отказ на сессию), пропускает внешние пути
 * и устаревший граф (`needsUpdate`).
 */

import { isAbsolute, resolve } from 'node:path'

export const DEFAULT_WINDOW_MS = 30 * 60 * 1000
export const DEFAULT_NUDGE_CAP = 5

const READ_GREP_NAMES = new Set(['Read', 'Grep', 'read_file', 'grep_search', 'view_file'])
const GRAPH_TOOL_RE =
  /(?:^|__)project_(?:graph_search|context|report|impact|pr_impact|call_path)$/i

const NUDGE_TEXT =
  '[ob2h graph-first] Проект проиндексирован в ob2h: сначала сориентируйся через ' +
  'project_context(mode="repo_map") или project_graph_search.'

const STRICT_DENY_TEXT =
  '[ob2h graph-first] Сначала выполни project_context(mode="repo_map") или ' +
  'project_graph_search (единоразовый строгий стоп на сессию).'

function normalizePath(p) {
  if (!p || typeof p !== 'string') return ''
  let s = p.trim()
  if (s.startsWith('\\\\?\\') || s.startsWith('//?/')) s = s.slice(4)
  s = s.replace(/\\/g, '/').replace(/\/+$/, '')
  if (process.platform === 'win32' || /^[A-Za-z]:\//.test(s)) {
    s = s.toLowerCase()
  }
  return s
}

export function isInsideRoot(targetPath, projectRoot) {
  const root = normalizePath(projectRoot)
  if (!root || !targetPath || typeof targetPath !== 'string') return false
  const candidate = isAbsolute(targetPath) ? targetPath : resolve(projectRoot, targetPath)
  const norm = normalizePath(candidate)
  return norm === root || norm.startsWith(`${root}/`)
}

export function isGraphOrientationTool(toolName) {
  return typeof toolName === 'string' && GRAPH_TOOL_RE.test(toolName.trim())
}

export class GraphFirstGuard {
  /**
   * @param {object} [options]
   * @param {number} [options.windowMs]
   * @param {number} [options.nudgeCap]
   * @param {boolean} [options.strict]
   * @param {Record<string, string|undefined>} [options.env]
   */
  constructor(options = {}) {
    const env = options.env ?? process.env
    const envCap = Number.parseInt(String(env.OB2H_GUARD_NUDGE_CAP ?? ''), 10)
    const envStrict = ['1', 'true', 'on'].includes(
      String(env.OB2H_GUARD_STRICT ?? '').trim().toLowerCase(),
    )
    this.windowMs = options.windowMs ?? DEFAULT_WINDOW_MS
    this.nudgeCap =
      options.nudgeCap ?? (Number.isFinite(envCap) && envCap >= 0 ? envCap : DEFAULT_NUDGE_CAP)
    this.strict = options.strict ?? envStrict
    /** @type {Map<string, {lastGraphCallMs: number, nudges: number, strictDenied: boolean}>} */
    this.sessions = new Map()
  }

  #state(sessionId) {
    const sid = sessionId || 'default'
    let st = this.sessions.get(sid)
    if (!st) {
      st = { lastGraphCallMs: 0, nudges: 0, strictDenied: false }
      this.sessions.set(sid, st)
    }
    return st
  }

  /** Зафиксировать вызов графового инструмента — открывает 30-минутное «зелёное» окно. */
  recordToolUse(sessionId, toolName, nowMs = Date.now()) {
    if (!isGraphOrientationTool(toolName)) return false
    const st = this.#state(sessionId)
    st.lastGraphCallMs = nowMs
    st.strictDenied = false
    return true
  }

  /** Сбросить счётчики после компактификации контекста (SessionStart:compact). */
  resetOnCompact(sessionId) {
    this.sessions.set(sessionId || 'default', {
      lastGraphCallMs: 0,
      nudges: 0,
      strictDenied: false,
    })
  }

  /**
   * Проверить Read/Grep вызов по файлу проекта.
   * Возвращает `{ action: 'allow' | 'nudge' | 'deny', message?: string }`.
   */
  checkReadGrep({
    sessionId = 'default',
    toolName = '',
    targetPath = '',
    projectRoot = '',
    needsUpdate = false,
    nowMs = Date.now(),
  } = {}) {
    try {
      if (!READ_GREP_NAMES.has(toolName)) return { action: 'allow' }
      if (!projectRoot || !targetPath) return { action: 'allow' }
      if (needsUpdate) return { action: 'allow' }
      if (!isInsideRoot(targetPath, projectRoot)) return { action: 'allow' }

      const st = this.#state(sessionId)
      if (st.lastGraphCallMs > 0 && nowMs - st.lastGraphCallMs <= this.windowMs) {
        return { action: 'allow' }
      }
      if (this.strict && !st.strictDenied) {
        st.strictDenied = true
        return { action: 'deny', message: STRICT_DENY_TEXT }
      }
      if (st.nudges >= this.nudgeCap) {
        return { action: 'allow' }
      }
      st.nudges += 1
      return { action: 'nudge', message: NUDGE_TEXT }
    } catch {
      return { action: 'allow' }
    }
  }

  clear() {
    this.sessions.clear()
  }
}
