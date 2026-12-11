# ob2h MCP Migration Reference (`v1.x -> v2.1`)

Quick lookup for migrating legacy v1.x agent prompts, scripts, and harness plugins to the **59-tool ob2h v2.1** MCP contract (schema v14 / M14).

## Parameter & Tool Migration Table

| Legacy Pattern (`v1.x`) | Current Contract (`v2.1`) | Why It Matters |
|---|---|---|
| Blind `Grep`/`Read` across indexed repo | `project_context(id, mode="repo_map", max_tokens=2048, with_memory=true)` or `project_graph_search(id, query, mode="hybrid")` | Uses U-PPR + sub-token FTS5 + memory overlay instead of flooding context |
| Reading entire 500-line spec `.md` files | `doc_section(path, heading, id?)` *(tool #58)* | Live section slice respecting code fences + frontmatter + `redact_for_capture`, zero DB staleness |
| Manual per-file `project_impact` on a PR | `project_pr_impact(id?, base_ref, head_ref="HEAD", min_confidence=0.5, format?)` *(tool #59)* | Single call aggregates `analyze_impact`, `TESTED_BY`, forgotten `CO_CHANGES_WITH`, and `Rationale` |
| `project_impact(symbol)` without threshold | `project_impact(symbol_or_path, min_confidence=0.5)` (or `0.7` strict) | Controls virtual-call heuristics and `CO_CHANGES_WITH`; returns `TESTED_BY` + `Rationale` |
| `graph_reason(query)` without budget/scope | `graph_reason(query, scope="all", max_tokens=2048)` | Enables Elbow Cutoff AST skeleton + memory PPR within strict token budget |
| ASCII-only `project_call_path` output | `project_call_path(..., format="mermaid")` | Emits valid `flowchart LR` for UI/docs rendering (`format="markdown"` remains default) |
| `memory_forget(key)` to remove near-duplicates | `memory_merge(keys=[...], canonical_key=...)` | Preserves `memory_links`, provenance, and LWW tombstones |
| Waiting for Dream to downrank noisy graph hub | `memory_feedback(node_id=..., verdict="unhelpful")` | Instant Mute Node (`trust_score *= 0.3` on `graph_nodes`) |
| `memory_timeline(anchor, before, after)` across synced hosts | `memory_timeline(after_ms=<epoch_ms>, limit=10)` | Sync-safe epoch-ms cursor (`next_after_ms`) immune to `pc <-> vps` insertion shifts |
| Generic `memory_context()` after context compaction | `memory_context(project_id=..., max_chars=2048, post_compact=true)` | Deterministic LLM-free greedy packing (`gotcha/error > decision > slot > memory` + pointer fallback) |
| Ad-hoc keys for architectural decisions | `memory_save(key="decision:<subject>", category="decision", ...)` | Upsert-by-key keeps one canonical record per subject without LLM dedup |
| Recording review issues only in free-text `result` | `ralph_iteration(..., findings=[{"kind": "doubt_review", ...}])` | Structured fresh-context review trail while preserving ADR-K4 (`auto_verdict` strictly from `tests_summary`) |

## Reserved & Safety Contracts

- **Secrets Vault:** `secrets_get` requires explicit user confirmation; never invoke in autonomous loops.
- **Warmup Fallback:** `memory_search` returning `degraded_mode: "warming_up_embeddings"` includes `warming_seconds_left`; FTS5 + U-PPR results remain immediately usable.
- **Database Schema:** v14 (M14) adds nullable `meta` columns to `graph_edges` (`also_seen`) and `graph_nodes` (semantic shrink guard) without breaking v13 readers.
