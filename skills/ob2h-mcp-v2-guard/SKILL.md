---
name: ob2h-mcp-v2-guard
description: Enforces the current ob2h v2.1 MCP tool contract (59 tools, U-PPR, Mute Node, token-budgeted AST skeletons, confidence-filtered blast radius, Rationale nodes, doc_section, project_pr_impact, epoch-ms timeline, post-compaction context, lessons, slots, and Ralph Knowledge Layer) and prevents legacy v1.x usage patterns. Use when calling ob2h MCP tools, integrating ob2h into a harness, or reviewing code/prompts that invoke ob2h memory, graph, or Ralph tools.
---

# ob2h MCP v2.1 Contract Guardrail

## Overview

`ob2h` v2.1 (schema v14 / M14, 59 MCP tools) extends v2.0 (`U-PPR`, Elbow Cutoff AST skeletons, `TESTED_BY`, `CO_CHANGES_WITH`, Instant Negative Feedback / `Mute Node`, `lessons`, `slots`, `Ralph Knowledge Layer`) with `Rationale` (`EXPLAINS`) nodes, on-demand `doc_section`, aggregated `project_pr_impact`, Mermaid call-flow rendering (`format="mermaid"`), cross-host `after_ms` timeline pagination, deterministic `post_compact=true` memory context, and `findings[].kind = "doubt_review"`. Agents prompted on v1.x patterns frequently omit v2.x parameters, run blind `Grep` loops instead of graph queries, or bypass `lesson_recall`.

See [references/migration.md](references/migration.md) for the exact `v1.x -> v2.1` parameter migration table.

## When to Use

- Before querying project architecture, dependencies, PR impact, or refactoring blast radius in any `ob2h`-indexed repository.
- When writing or updating harness plugins (`plugin/dsh-ob2h`, `plugin/ob2h`, `plugins/ob2h`) or `SKILL.md` files that call `ob2h`.
- When inspecting or mutating long-term memory, slots, lessons, timeline cursors, or Ralph iterations via MCP.

**When NOT to use:**

- When working in repositories where `ob2h` MCP is not configured and no `ob2h` integration code is being modified.

## Process

1. **Orient via Graph First (never blind-grep first):**
   - Call `project_context(id, mode="repo_map", max_tokens=2048, with_memory=true)` or `project_graph_search(id, query, mode="hybrid")` before running broad `Grep`/`Read` scans.
   - Use `graph_reason(query, scope="all", max_tokens=2048)` for an Elbow-Cutoff AST skeleton + memory PPR subgraph instead of dumping entire files.
   - Use `doc_section(path, heading, id)` to read a single Markdown specification section on the fly instead of loading 500-line spec files into context.
2. **Recall Procedural Lessons Before Non-Trivial Decisions:**
   - Call `lesson_recall(query, project=...)` before architectural changes or retries so known `gotcha`s are not repeated.
   - Reinforce working lessons with `lesson_save`; never delete lessons unless explicitly asked.
3. **Use Confidence-Aware Blast Radius & PR Impact Before Refactoring:**
   - Call `project_impact(symbol_or_path, min_confidence=0.5)` (includes virtual calls, `CO_CHANGES_WITH`, `TESTED_BY` tests, and `Rationale` notes) or `min_confidence=0.7` for strict `RESOLVED`/`SYNTAX` edges only.
   - For multi-file diffs or PR reviews, call `project_pr_impact(id, base_ref, head_ref="HEAD", min_confidence=0.5)` to collect impacted symbols, mandatory `TESTED_BY` tests, forgotten `CO_CHANGES_WITH` partner files, and `Rationale` warnings in one call.
   - Pass `format="mermaid"` to `project_call_path` or `project_pr_impact` when a visual call-flow diagram is needed.
4. **Use Stable Pagination, Post-Compaction Recovery & Subject Keys:**
   - Use `memory_timeline(after_ms=..., limit=...)` for stable cross-host (`pc <-> vps`) pagination instead of fragile sequential offsets.
   - Use `memory_context(project_id=..., max_chars=2048, post_compact=true)` after context compaction for deterministic, LLM-free budgeted recovery (`gotcha/error > decision > slot > memory`).
   - Persist architectural decisions with stable keys `decision:<subject>` via `memory_save` so updates cleanly overwrite prior wording without creating duplicates.
5. **Apply Instant Negative Feedback (`Mute Node`) on Noisy Retrieval:**
   - If a graph node pollutes `U-PPR` results, call `memory_feedback(node_id=..., verdict="unhelpful")` (`trust_score *= 0.3`) immediately instead of waiting for nightly Dream.
6. **Respect Ralph Loop & Safety Anti-Patterns (NEVER DO):**
   - NEVER call `memory_forget` to clean up near-duplicates — use `memory_merge(keys=[...], canonical_key=...)` so links and tombstones remain intact.
   - NEVER call `secrets_get` automatically — only on explicit user instruction.
   - NEVER assume `memory_search` failed permanently when `degraded_mode: "warming_up_embeddings"` is returned — check `warming_seconds_left` and rely on immediate FTS5 + U-PPR fallback.
   - NEVER bypass `ralph_iteration` / `auto_verdict` (ADR-K4); log adversarial review issues as `findings[].kind = "doubt_review"`.
   - NEVER pass unbounded dumps into `slot_append` — respect `size_limit` and compact via `slot_replace`.

## Common Rationalizations

- *"Grep is faster than calling `project_graph_search`"* — Wrong: `Grep` misses `CO_CHANGES_WITH`, `TESTED_BY`, `Rationale` (`EXPLAINS`) nodes, and `U-PPR` ranking, and bloats the context window.
- *"I can read the whole 400-line spec file instead of calling `doc_section`"* — Wrong: `doc_section` streams only the target section with secret redaction and zero staleness.
- *"I remember how `ob2h` v1 worked, no need for `max_tokens`, `min_confidence`, or `after_ms`"* — Wrong: omitting v2.1 parameters forfeits Elbow Cutoff, `TESTED_BY` filtering, and sync-safe pagination.
- *"Tests are green, so I don't need to log a `doubt_review` finding"* — Wrong: ADR-K4 keeps `auto_verdict` strictly test-driven while `doubt_review` captures architectural risks without falsifying test verdicts.

## Red Flags

- Three or more consecutive `Grep`/`Read` calls on an indexed project without a single `project_context` / `project_graph_search` call.
- Editing a shared symbol without checking `project_impact` (including `Rationale` and `TESTED_BY`) or `project_pr_impact`.
- Deleting duplicate memories with `memory_forget` instead of `memory_merge`.
- Calling `secrets_get` inside autonomous loops (`ralph`, `autodream`) without direct user instruction.
- Loading full spec files when only a single Markdown heading is needed (`doc_section`).

## Verification

- Confirm every `ob2h` MCP call uses valid v2.1 parameter names (`scope`, `max_tokens`, `min_confidence`, `node_id`, `with_memory`, `after_ms`, `post_compact`, `format`).
- Confirm `project_impact` / `project_pr_impact` `TESTED_BY` tests were executed and `Rationale` notes were respected before deleting or rewriting guarded code.
- Confirm no `secrets_get` calls were introduced into autonomous loops and no duplicate `decision:*` keys were created with `memory_forget` workarounds.
