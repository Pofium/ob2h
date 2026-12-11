/**
 * Ф83.4: юнит-тесты Graph-First Guard — покрывают `plugin/dsh-ob2h/lib/guard.js`
 * и `plugins/ob2h/hooks/graph_first_guard.mjs` (Claude Code / ZCode PreToolUse хук).
 */

import { test } from 'node:test'
import assert from 'node:assert/strict'
import { GraphFirstGuard } from '../lib/guard.js'
import {
  DEFAULT_WINDOW_MS,
  createDefaultState,
  evaluateHookEvent,
} from '../../../plugins/ob2h/hooks/graph_first_guard.mjs'

const ROOT = 'C:/Projects/sample-repo'

test('DSH GraphFirstGuard: soft-nudge до капа 5, 30-мин окно после графа и сброс на compact', () => {
  const guard = new GraphFirstGuard({ nudgeCap: 5, strict: false })
  const t0 = 1_700_000_000_000

  // 1..5: мягкие подсказки (не блокируют)
  for (let i = 0; i < 5; i += 1) {
    const res = guard.checkReadGrep({
      sessionId: 's1',
      toolName: 'Read',
      targetPath: `${ROOT}/src/main.rs`,
      projectRoot: ROOT,
      nowMs: t0 + i * 1000,
    })
    assert.equal(res.action, 'nudge', `nudge #${i + 1}`)
    assert.match(res.message, /project_graph_search/)
  }

  // 6-й вызов упирается в кап OB2H_GUARD_NUDGE_CAP=5 → allow без спама
  const capped = guard.checkReadGrep({
    sessionId: 's1',
    toolName: 'Grep',
    targetPath: `${ROOT}/src/lib.rs`,
    projectRoot: ROOT,
    nowMs: t0 + 10_000,
  })
  assert.equal(capped.action, 'allow')

  // Сброс на compact возвращает способность подсказывать
  guard.resetOnCompact('s1')
  const afterCompact = guard.checkReadGrep({
    sessionId: 's1',
    toolName: 'Read',
    targetPath: `${ROOT}/src/lib.rs`,
    projectRoot: ROOT,
    nowMs: t0 + 20_000,
  })
  assert.equal(afterCompact.action, 'nudge')

  // Вызов project_graph_search открывает 30-минутное зелёное окно
  assert.equal(guard.recordToolUse('s1', 'mcp__ob2h__project_graph_search', t0 + 25_000), true)
  const inWindow = guard.checkReadGrep({
    sessionId: 's1',
    toolName: 'Read',
    targetPath: `${ROOT}/src/lib.rs`,
    projectRoot: ROOT,
    nowMs: t0 + 25_000 + 10 * 60 * 1000,
  })
  assert.equal(inWindow.action, 'allow')

  // После истечения 30 минут снова мягкая подсказка
  const expired = guard.checkReadGrep({
    sessionId: 's1',
    toolName: 'Grep',
    targetPath: `${ROOT}/src/lib.rs`,
    projectRoot: ROOT,
    nowMs: t0 + 25_000 + DEFAULT_WINDOW_MS + 1000,
  })
  assert.equal(expired.action, 'nudge')
})

test('DSH GraphFirstGuard: strict=true даёт ровно 1 отказ на сессию, внешние файлы и needsUpdate пропускаются', () => {
  const guard = new GraphFirstGuard({ strict: true, nudgeCap: 5 })
  const t0 = 1_700_000_000_000

  // Внешний файл вне корня проекта — никогда не блокируется и не нуджится
  assert.equal(
    guard.checkReadGrep({
      sessionId: 's2',
      toolName: 'Read',
      targetPath: 'C:/Other/secret.txt',
      projectRoot: ROOT,
      nowMs: t0,
    }).action,
    'allow',
  )

  // Префикс-обманка (sample-repo-extra) — внешний путь
  assert.equal(
    guard.checkReadGrep({
      sessionId: 's2',
      toolName: 'Read',
      targetPath: 'C:/Projects/sample-repo-extra/src/a.rs',
      projectRoot: ROOT,
      nowMs: t0,
    }).action,
    'allow',
  )

  // Устаревший граф (needsUpdate=true) — пропуск
  assert.equal(
    guard.checkReadGrep({
      sessionId: 's2',
      toolName: 'Read',
      targetPath: `${ROOT}/src/a.rs`,
      projectRoot: ROOT,
      needsUpdate: true,
      nowMs: t0,
    }).action,
    'allow',
  )

  // Первый Read в проекте при strict=true → 1 вежливый отказ
  const first = guard.checkReadGrep({
    sessionId: 's2',
    toolName: 'Read',
    targetPath: `${ROOT}/src/a.rs`,
    projectRoot: ROOT,
    nowMs: t0,
  })
  assert.equal(first.action, 'deny')

  // Второй Read в той же сессии → НЕ блокирует (переходит в мягкий nudge)
  const second = guard.checkReadGrep({
    sessionId: 's2',
    toolName: 'Read',
    targetPath: `${ROOT}/src/a.rs`,
    projectRoot: ROOT,
    nowMs: t0 + 1000,
  })
  assert.equal(second.action, 'nudge')
})

test('Claude/ZCode hook graph_first_guard.mjs: PreToolUse, PostToolUse, SessionStart:compact, strict & fail-open', () => {
  const t0 = 1_700_000_000_000
  const projects = [{ root_path: ROOT, last_scanned_at: new Date(t0 - 60_000).toISOString() }]
  let st = createDefaultState()

  // 1. Soft nudge в режиме по умолчанию
  let res = evaluateHookEvent(
    { hook_event_name: 'PreToolUse', tool_name: 'Grep', tool_input: { path: `${ROOT}/src` } },
    st,
    { projects, env: {}, nowMs: t0 },
  )
  st = res.state
  assert.match(res.output?.hookSpecificOutput?.additionalContext ?? '', /project_graph_search/)
  assert.equal(st.nudges, 1)

  // 2. PostToolUse на mcp__ob2h__project_context открывает 30-мин окно
  res = evaluateHookEvent(
    { hook_event_name: 'PostToolUse', tool_name: 'mcp__ob2h__project_context' },
    st,
    { projects, env: {}, nowMs: t0 + 5_000 },
  )
  st = res.state
  assert.equal(st.lastGraphCallMs, t0 + 5_000)

  res = evaluateHookEvent(
    { hook_event_name: 'PreToolUse', tool_name: 'Read', tool_input: { file_path: `${ROOT}/src/x.rs` } },
    st,
    { projects, env: {}, nowMs: t0 + 10_000 },
  )
  assert.deepEqual(res.output, {})

  // 3. SessionStart:compact сбрасывает состояние
  res = evaluateHookEvent(
    { hook_event_name: 'SessionStart', source: 'compact' },
    st,
    { projects, env: {}, nowMs: t0 + 20_000 },
  )
  st = res.state
  assert.equal(st.nudges, 0)
  assert.equal(st.lastGraphCallMs, 0)

  // 4. OB2H_GUARD_STRICT=1 → ровно 1 deny, затем nudge
  res = evaluateHookEvent(
    { hook_event_name: 'PreToolUse', tool_name: 'Read', tool_input: { file_path: `${ROOT}/src/x.rs` } },
    st,
    { projects, env: { OB2H_GUARD_STRICT: '1' }, nowMs: t0 + 25_000 },
  )
  st = res.state
  assert.equal(res.output?.hookSpecificOutput?.permissionDecision, 'deny')
  assert.equal(st.strictDenied, true)

  res = evaluateHookEvent(
    { hook_event_name: 'PreToolUse', tool_name: 'Read', tool_input: { file_path: `${ROOT}/src/x.rs` } },
    st,
    { projects, env: { OB2H_GUARD_STRICT: '1' }, nowMs: t0 + 26_000 },
  )
  assert.equal(res.output?.hookSpecificOutput?.permissionDecision, undefined)
  assert.match(res.output?.hookSpecificOutput?.additionalContext ?? '', /ob2h graph-first/)

  // 5. Устаревший граф (needs_update) и внешний файл → тихий пропуск
  const staleRes = evaluateHookEvent(
    { hook_event_name: 'PreToolUse', tool_name: 'Read', tool_input: { file_path: `${ROOT}/src/x.rs` } },
    createDefaultState(),
    { projects: [{ root_path: ROOT, needs_update: true }], env: { OB2H_GUARD_STRICT: '1' }, nowMs: t0 },
  )
  assert.deepEqual(staleRes.output, {})

  const extRes = evaluateHookEvent(
    { hook_event_name: 'PreToolUse', tool_name: 'Read', tool_input: { file_path: 'C:/Temp/other.md' } },
    createDefaultState(),
    { projects, env: { OB2H_GUARD_STRICT: '1' }, nowMs: t0 },
  )
  assert.deepEqual(extRes.output, {})
})
