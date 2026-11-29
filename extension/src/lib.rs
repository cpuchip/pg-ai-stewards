//! pg_ai_stewards — Phase 1, step 2.
//!
//! Scope of this revision:
//!   1. Bgworker registered via `shared_preload_libraries`.
//!   2. `stewards.work_queue` table for asynchronous work.
//!   3. `stewards.enqueue(kind, provider, payload)` — produces work.
//!   4. Bgworker polls every 500ms, claims one row at a time using
//!      `FOR UPDATE SKIP LOCKED`, runs a stub "echo" provider,
//!      writes result back, `NOTIFY stewards_done '<id>'`.
//!   5. Provider registry parsed from `STEWARDS_PROVIDER_*` env vars
//!      at worker startup. Visible (without secrets) via
//!      `stewards.providers_loaded()`.
//!
//! Out of scope:
//!   - Real HTTP provider calls (tokio + reqwest land in step 6/7).
//!   - LISTEN-driven wake-up (we poll; NOTIFY on completion still works).
//!   - Brain schema (step 3).

use pgrx::prelude::*;

mod bgworker;
mod gcp_sa;
mod providers;
mod schema;
mod tools;
mod types;
mod yaml;
use providers::{Provider, ProviderRegistry, ProviderSummary, PROVIDER_REGISTRY};

::pgrx::pg_module_magic!();


// =====================================================================
// The install chain — consolidated into themed VOLUME files.
//
// (feat/lightening, 2026-07-07) The historical 109-file chain
// (00-config.sql … 107-lifeless-core.sql, incl. 15a/15b) was consolidated
// into 28 contiguous themed volumes. Each volume is a BYTE-PRESERVING
// concatenation of the original files in pgrx topological install order,
// separated only by `-- ===== [was <file>] =====` banners — no semantic
// edits. extension/verify-consolidation.py proves the move byte-for-byte
// against the pre-consolidation git blobs; extension/consolidation-map.txt
// records old-file -> volume (read by verify-consolidation.py and by
// scripts/migrate.sh to adopt an old-name ledger onto the volumes).
//
// The volumes form a LINEAR requires chain (each requires the previous).
// Because every volume is a contiguous segment of a valid topological
// linearization of the old requires DAG, a linear chain reproduces the
// exact install order — including the two non-numeric moves the old DAG
// forced: 36-judge-local-routing installs right after 16-subagents (its
// only dep), and 35-research-doc-construction installs dead last (a DAG
// sink). Both are now baked into their volumes at fixed textual positions.
//
// The six future-PACK files (14-fanout-brainstorm, 83-code-graph, 87-lab,
// 98-crawler, 99-route-intake, 101-lab-dispatch) stay as their own
// single-file volumes so the D2A pack-extraction option remains clean.
//
// Idempotency is unchanged: every block uses CREATE OR REPLACE, ADD COLUMN
// IF NOT EXISTS, ON CONFLICT DO UPDATE, etc.
// =====================================================================

// v00-foundations.sql — was: 00-config, 01-graph, 02-workstreams
extension_sql_file!(
    "../v00-foundations.sql",
    name = "create_v00_foundations",
    requires = ["create_doc_show"],
);

// v01-work-substrate.sql — was: 03-watchman, 04-work-items, 05-mcp-bridge, 06-cost, 07-steward
extension_sql_file!(
    "../v01-work-substrate.sql",
    name = "create_v01_work_substrate",
    requires = ["create_v00_foundations"],
);

// v02-governance.sql — was: 08-gates, 09-intents-covenants, 10-sabbath-atonement, 11-trust, 12-council, 13-research-pipelines
extension_sql_file!(
    "../v02-governance.sql",
    name = "create_v02_governance",
    requires = ["create_v01_work_substrate"],
);

// v03-fanout-brainstorm.sql — was: 14-fanout-brainstorm
extension_sql_file!(
    "../v03-fanout-brainstorm.sql",
    name = "create_v03_fanout_brainstorm",
    requires = ["create_v02_governance"],
);

// v04-context-engine.sql — was: 15a-context-engrams, 15b-context-surface
extension_sql_file!(
    "../v04-context-engine.sql",
    name = "create_v04_context_engine",
    requires = ["create_v03_fanout_brainstorm"],
);

// v05-subagents.sql — was: 16-subagents, 36-judge-local-routing
extension_sql_file!(
    "../v05-subagents.sql",
    name = "create_v05_subagents",
    requires = ["create_v04_context_engine"],
);

// v06-agents-runtime.sql — was: 17-personas, 18-scheduler, 19-models, 20-coder, 21-compact-context, 22-reflect-steward, 23-reflect-watchman
extension_sql_file!(
    "../v06-agents-runtime.sql",
    name = "create_v06_agents_runtime",
    requires = ["create_v05_subagents"],
);

// v07-agent-surface.sql — was: 24-skills, 25-corpus, 26-productivity, 27-context-search, 28-guard-autoresume, 29-intent-private-routing, 30-tool-primers
extension_sql_file!(
    "../v07-agent-surface.sql",
    name = "create_v07_agent_surface",
    requires = ["create_v06_agents_runtime"],
);

// v08-aliases-docbuilder.sql — was: 31-model-aliases, 32-alias-failover, 33-page-in, 34-doc-builder
extension_sql_file!(
    "../v08-aliases-docbuilder.sql",
    name = "create_v08_aliases_docbuilder",
    requires = ["create_v07_agent_surface"],
);

// v09-routing-and-hinge.sql — was: 37-tool-groups, 38-edge-vocabulary, 39-hinge, 40-rte, 41-memory-tend, 42-route-on, 43-request-research, 44-graph-organize
extension_sql_file!(
    "../v09-routing-and-hinge.sql",
    name = "create_v09_routing_and_hinge",
    requires = ["create_v08_aliases_docbuilder"],
);

// v10-chat.sql — was: 45-work-item-chat, 46-chat-tasks, 47-multimodal, 48-chat-attachments, 49-doc-extract, 50-doc-build, 51-rich-chat-hardening, 52-session-scoped-tools, 53-explore-repos
extension_sql_file!(
    "../v10-chat.sql",
    name = "create_v10_chat",
    requires = ["create_v09_routing_and_hinge"],
);

// v11-loreworks.sql — was: 54-loreworks, 55-loreworks-build, 56-trajectory-critic, 57-loreworks-chat, 58-world-edge-audit, 59-self-improvement, 60-chat-model-pin, 61-world-build-worklist, 62-orientation, 63-orient-survey, 64-auto-critique
extension_sql_file!(
    "../v11-loreworks.sql",
    name = "create_v11_loreworks",
    requires = ["create_v10_chat"],
);

// v12-rigor.sql — was: 65-rigor-mode, 66-rigor-verify, 67-rigor-force-final, 68-model-fallback-hardening
extension_sql_file!(
    "../v12-rigor.sql",
    name = "create_v12_rigor",
    requires = ["create_v11_loreworks"],
);

// v13-a2a.sql — was: 69-a2a-engine, 70-hinge-decouple
extension_sql_file!(
    "../v13-a2a.sql",
    name = "create_v13_a2a",
    requires = ["create_v12_rigor"],
);

// v14-search-and-disclosure.sql — was: 71-hybrid-rrf, 72-hybrid-rrf-everywhere, 73-brain-hybrid, 74-north-star, 75-wire-brain-hybrid, 76-wire-engram-search, 77-tool-shelf, 78-yt-slide-frames, 79-bineval, 80-rest, 81-spiral-oracle
extension_sql_file!(
    "../v14-search-and-disclosure.sql",
    name = "create_v14_search_and_disclosure",
    requires = ["create_v13_a2a"],
);

// v15-world-graph.sql — was: 82-world-graph
extension_sql_file!(
    "../v15-world-graph.sql",
    name = "create_v15_world_graph",
    requires = ["create_v14_search_and_disclosure"],
);

// v16-code-graph.sql — was: 83-code-graph
extension_sql_file!(
    "../v16-code-graph.sql",
    name = "create_v16_code_graph",
    requires = ["create_v15_world_graph"],
);

// v17-gates-worldchat.sql — was: 84-tool-effect-gate, 85-world-chat, 86-sticky-agent-family
extension_sql_file!(
    "../v17-gates-worldchat.sql",
    name = "create_v17_gates_worldchat",
    requires = ["create_v16_code_graph"],
);

// v18-lab.sql — was: 87-lab
extension_sql_file!(
    "../v18-lab.sql",
    name = "create_v18_lab",
    requires = ["create_v17_gates_worldchat"],
);

// v19-platform.sql — was: 88-credentials, 89-attention, 90-harness-executor, 91-core-compat
extension_sql_file!(
    "../v19-platform.sql",
    name = "create_v19_platform",
    requires = ["create_v18_lab"],
);

// v20-wiki.sql — was: 92-wiki, 93-recall, 94-wiki-curator, 95-model-role-toggles, 96-wiki-assets, 97-world-wiki-bridge
extension_sql_file!(
    "../v20-wiki.sql",
    name = "create_v20_wiki",
    requires = ["create_v19_platform"],
);

// v21-crawler.sql — was: 98-crawler
extension_sql_file!(
    "../v21-crawler.sql",
    name = "create_v21_crawler",
    requires = ["create_v20_wiki"],
);

// v22-route-intake.sql — was: 99-route-intake
extension_sql_file!(
    "../v22-route-intake.sql",
    name = "create_v22_route_intake",
    requires = ["create_v21_crawler"],
);

// v23-schedule-chat.sql — was: 100-schedule-chat
extension_sql_file!(
    "../v23-schedule-chat.sql",
    name = "create_v23_schedule_chat",
    requires = ["create_v22_route_intake"],
);

// v24-lab-dispatch.sql — was: 101-lab-dispatch
extension_sql_file!(
    "../v24-lab-dispatch.sql",
    name = "create_v24_lab_dispatch",
    requires = ["create_v23_schedule_chat"],
);

// v25-war-game.sql — was: 102-war-game, 103-abort-conditions
extension_sql_file!(
    "../v25-war-game.sql",
    name = "create_v25_war_game",
    requires = ["create_v24_lab_dispatch"],
);

// v26-knowledge.sql — was: 104-observations, 105-seams, 106-schedule-visibility
extension_sql_file!(
    "../v26-knowledge.sql",
    name = "create_v26_knowledge",
    requires = ["create_v25_war_game"],
);

// v27-lifeless-core.sql — was: 107-lifeless-core, 35-research-doc-construction
extension_sql_file!(
    "../v27-lifeless-core.sql",
    name = "create_v27_lifeless_core",
    requires = ["create_v26_knowledge"],
);

// v28-files-interface.sql — NEW (feat/files-interface): ingest-by-drop +
// the knowledge projection tree, the two ratified files-interface
// increments (.spec/proposals/files-as-interface-db-as-engine.md,
// Layer 3 / lightening item 6). Companion bridge loops:
// cmd/stewards-mcp/dropwatcher.go + projector.go.
extension_sql_file!(
    "../v28-files-interface.sql",
    name = "create_v28_files_interface",
    requires = ["create_v27_lifeless_core"],
);

// v29-normalize.sql — NEW (feat/full-treatment): the NORMALIZE primitive
// (typed doc_facts + evidence_items with missing-as-first-class + the
// deterministic parser floor + on-demand structural doc_sections) and
// the file-drop honesty patch (status=error rings needs_attention,
// deduped per path). Panel mandate:
// .spec/wargames/2026-07-07-pipelines-skeleton/SYNTHESIS.md.
extension_sql_file!(
    "../v29-normalize.sql",
    name = "create_v29_normalize",
    requires = ["create_v28_files_interface"],
);

// v30-workspaces.sql — NEW (feat/full-treatment, Builder M): the
// DB-projected WORKSPACE — opt-in writable projection scopes
// (knowledge_workspaces registry, workspace catalog riding the v28
// projector, sha-triple write-back with conflict parking + needs_attention,
// per .spec/proposals/db-projected-workspace.md P1). Companion bridge
// loops: cmd/stewards-mcp/workspacewatcher.go + the workspace pass in
// projector.go; CLI: `stewards-cli workspace`. (Built against v28 in an
// isolated worktree; re-pointed onto v29 at integration to keep the
// linear volume chain linear.)
extension_sql_file!(
    "../v30-workspaces.sql",
    name = "create_v30_workspaces",
    requires = ["create_v29_normalize"],
);

// v31-steward-park.sql — NEW (#338): park tick-errored items out of the
// steward retry lane. Re-authors steward_tick (previous full author:
// v27/107) so a per-item exception — classically pick_model's "no
// stage_models row" on an item with no routing config — parks the item
// at awaiting_review (visible in the bell) instead of leaving the row
// untouched to monopolize the LIMIT-10 lane every 30s tick (the
// starvation churn found live 2026-07-07).
extension_sql_file!(
    "../v31-steward-park.sql",
    name = "create_v31_steward_park",
    requires = ["create_v30_workspaces"],
);

// v32-dispatch-honesty.sql — NEW: three dispatch-honesty re-authors.
// (1) work_item_dispatch_stage + _safe (last full author v08/31-aliases,
//     v27/107 for _safe): an item work_items.model_override that names an
//     unusable CONCRETE model is now REFUSED (clear error naming the
//     override) instead of being silently swapped by M.2 capability
//     substitution — the "unstick pin" that never took. (2) enqueue_model_probe
//     + trigger_resolve_model_probe (v06/M.4): the probe body declares
//     stream:true so it exercises the SAME streaming path dispatch uses, and
//     supports_streaming is recorded as an honest streaming signal (#359).
// (3) reflect_guard_signals (v06): autonomous awaiting_review items no longer
//     count toward in_flight — v31 parks failures there and parked = waiting
//     on a human, so a park wave can no longer hold the autonomy pause open.
extension_sql_file!(
    "../v32-dispatch-honesty.sql",
    name = "create_v32_dispatch_honesty",
    requires = ["create_v31_steward_park"],
);

// v33-wargame-w2.sql — NEW (war-game W2): make the war-game's forks[] and
// assumptions[] outputs OPERATIONAL (aborts[] already shipped in v25 §103 +
// wired into steward_tick by v31). Adds work_items.route_on_override (per-item
// route_on layer), the wargame_apply_forks / wargame_surface_assumptions /
// wargame_materialize helpers, re-authors war_game_capture (v25 §103 body +1
// call) to materialize on release, and re-authors work_item_advance (v09 body
// +1 CASE) to read the per-item override before the shared pipeline's route_on.
//
// requires = create_v32_dispatch_honesty (stitched 2026-07-09 — bumped from
// create_v31_steward_park now that the sibling feat/dispatch-honesty branch's
// v32 landed on top of v31). This branch will NOT build standalone until
// v32-dispatch-honesty.sql exists on disk (merge feat/dispatch-honesty first,
// then this branch on top) — that keeps the volume chain linear:
// v31 -> v32 -> v33. (v34+ is reserved for other workers — do not claim it.)
extension_sql_file!(
    "../v33-wargame-w2.sql",
    name = "create_v33_wargame_w2",
    requires = ["create_v32_dispatch_honesty"],
);

// v34-park-honesty.sql — NEW (#362 half 2): the bell quotes the CURRENT
// failure, not a stale one. work_item_dispatch_stage (last full author v32 §1)
// set status='in_progress' on (re)dispatch but never cleared work_items.error
// — so a redispatch left a prior cycle's error on the row, and
// needs_attention's review bucket (question = coalesce(error, …)) quoted it.
// Live 2026-07-09: a July-5 qwen error was quoted for a July-9 deepseek park,
// nearly causing a false verdict. Re-authors the v32 §1 body VERBATIM except
// the terminal UPDATE now also sets error = NULL — the single redispatch
// chokepoint every path routes through (escalation_resolve + the attention
// answer API both call _safe -> this). A later re-park writes a fresh error;
// a success leaves it NULL. Later-file-wins re-author, same discipline as
// v31/v32/v33.
extension_sql_file!(
    "../v34-park-honesty.sql",
    name = "create_v34_park_honesty",
    requires = ["create_v33_wargame_w2"],
);

// v35-graph-lint.sql — NEW (S2): the graph-health lint. A deterministic oracle
// over the doc relationship graph (v00 nodes/edges + docs) that feeds
// memory-tend (41) a WORKLIST instead of vibes. Two views (graph_orphans =
// docs with inbound-degree zero over curated relationship edges; excluding
// auto-generated aggregation docs as sources so a generated catalog can't drown
// the signal — graph_dangling_edges = edges asserted to deleted/missing corpus
// docs), a graph_health() summary with a `healthy` boolean, a graph_health tool
// wired into the memory-tend tool group, and a later-file-wins re-author of the
// memory-tend pipeline template to read health first and report before→after.
// Purely additive tables/views/functions + two ON CONFLICT re-authors of v09's
// memory-tend tool_group and pipeline. requires = create_v34_park_honesty.
extension_sql_file!(
    "../v35-graph-lint.sql",
    name = "create_v35_graph_lint",
    requires = ["create_v34_park_honesty"],
);

// v36-keeper-constitution.sql — NEW (S3): the Knowledge-Keeper constitution. The
// three memory-write rules ported (prose IP) from Understory's Knowledge Keeper —
// ENRICH OVER CREATE, LINK BOTH WAYS, SUPERSEDE COMPLETELY (living-docs-only) —
// landed as DATA, not code. A keeper.record_kinds config seed + a
// keeper_doc_is_record(kind, frontmatter) predicate (the living-vs-record boundary
// rule 3 must not cross — reuses the Watchman's own frontmatter-exempt gate), a
// keeper_constitution() canonical-text function, and the rules spliced through
// BOTH channels S1 proved reach a client: a concise directive appended to the
// doc_create tool description (the universal fallback, reaching core + overlay
// digesters) and the full constitution appended to the research-summary/
// research-write build-stage prompts (the standards channel). Rule 2 names
// v35's graph_orphans as its detector, so constitution and oracle reference each
// other. Purely additive: one config seed, two functions, and two idempotent
// later-file-wins column/stage patches. requires = create_v35_graph_lint.
extension_sql_file!(
    "../v36-keeper-constitution.sql",
    name = "create_v36_keeper_constitution",
    requires = ["create_v35_graph_lint"],
);

// v37-verdict-regex-markdown.sql — the code-pr review/plan_review route_on
// verdict regexes (v09/42-route-on) anchored the verdict with `\s*`, which a
// markdown-bold verdict line ("**REVIEW: passes**") defeats — so a PASSING
// review was misread as revise and looped a correct change to the revise cap
// (work_item coder-proof-4, 2026-06-13). Data-only, idempotent: widens the
// leading class of both regexes to tolerate markdown emphasis/list/heading/
// quote/backtick markers while still line-anchoring the exact verdict token.
// requires = create_v36_keeper_constitution.
extension_sql_file!(
    "../v37-verdict-regex-markdown.sql",
    name = "create_v37_verdict_regex_markdown",
    requires = ["create_v36_keeper_constitution"],
);

// v38-crawl-continue-regex-markdown.sql — the crawl pipeline's step-loop
// "CRAWL: continue" route_on rule (v21) anchored the verdict with `\s*`, which
// a markdown-bold line ("**CRAWL: continue**") defeats — so a continue would be
// misread and, since step.next is NULL, the crawl STOPS prematurely. Same
// markdown-vulnerability class as v37, sibling pipeline; no failure observed
// yet (preventive). Data-only, idempotent: widens the leading class of the one
// regex, leaving the sibling empty-output rule untouched.
// requires = create_v37_verdict_regex_markdown.
extension_sql_file!(
    "../v38-crawl-continue-regex-markdown.sql",
    name = "create_v38_crawl_continue_regex_markdown",
    requires = ["create_v37_verdict_regex_markdown"],
);

// v39-pr-url-gate.sql — the code-pr `pr` stage (v06) has next=null and NO
// route_on, so it always falls through to a normal advance: it marked work
// `completed` with no PR (minimax-m2.5 dangling tool_calls; glm-5.2 pushed but
// never opened a PR). Data-only, idempotent: adds a route_on rule requiring a
// github PR URL in the stage output — loop back to `pr` (cap 2) then PARK
// awaiting_review honestly when absent. The honest-parking half only; no
// gate-continuation (architecture, human's call).
// requires = create_v38_crawl_continue_regex_markdown.
extension_sql_file!(
    "../v39-pr-url-gate.sql",
    name = "create_v39_pr_url_gate",
    requires = ["create_v38_crawl_continue_regex_markdown"],
);

// v40-probe-budget.sql — the auto-probe's max_tokens=128 (v32 dropped it
// 400 → 128) guarantees 0 content chars on always-reasoning models (thinking
// consumes the whole budget, finish=length), so trigger_resolve_model_probe
// falsely flips healthy local models unusable and routing silently reverts to
// cloud (live-proven 2026-07-18: thinkingcap-qwen3.6-27b failed the real probe
// minutes after passing real completions on the same router). Idempotent:
// re-authors enqueue_model_probe verbatim except max_tokens → 32768 (a
// ceiling, not a spend — terse models still stop after a sentence).
// requires = create_v39_pr_url_gate.
extension_sql_file!(
    "../v40-probe-budget.sql",
    name = "create_v40_probe_budget",
    requires = ["create_v39_pr_url_gate"],
);

// v41-graph-lint-exemptions.sql — the v35 graph-health lint counted two classes
// of NON-knowledge docs as orphans, drowning the real signal (live 2026-07-18:
// 214 of 267 orphans were storage/bookkeeping artifacts). Exempts them from the
// graph_orphans CANDIDATE set: (1) multi-part PDF ingestion chunks — a numbered
// slice (frontmatter.part) of a named parent (corpus) backed by an attachment or
// cut by doc-extract, a permanent false orphan (210); (2) fan-out/aggregation
// index docs (frontmatter.source_type ∈ config graph_lint.aggregate_index_source_types,
// default ["aggregate-children"]) (4). The v35 autogen-source SOURCE rule and raw
// video docs are DELIBERATELY untouched (a reserved design call). Data-only,
// idempotent (CREATE OR REPLACE + config ON CONFLICT DO NOTHING). Validated live
// in a rolled-back txn: orphans 267 → 53, dangling 0, missing 0, healthy false.
// requires = create_v40_probe_budget.
extension_sql_file!(
    "../v41-graph-lint-exemptions.sql",
    name = "create_v41_graph_lint_exemptions",
    requires = ["create_v40_probe_budget"],
);

// v42-unmined-sources.sql — the v35 lint counted auto-generated SOURCE docs
// (video/digest/crawl-page) that are cross-linked but whose only inbound links
// come from other autogen sources as ORPHANS — v35's autogen-source SOURCE
// exclusion working as designed, but the operator's ruling (2026-07-18) is that
// these are UNMINED, not orphaned: watched/filed/cross-linked, not yet drawn on
// by an authored study. Adds view graph_unmined_sources (autogen-source v35
// orphans with a discounted autogen inbound edge — a truly-edgeless video stays
// a plain orphan), removes that subset from graph_orphans, and adds unmined_count
// to graph_health()/graph_health_tool() (healthy formula unchanged — unmined does
// NOT block healthy). The v41-reserved design call. Data-only, idempotent
// (CREATE OR REPLACE views + DROP FUNCTION IF EXISTS/CREATE + tool_defs ON
// CONFLICT). Validated live in a rolled-back txn: v41 orphans 51 → v42 orphans 40
// + unmined 11, dangling 0, missing 0, healthy false.
// requires = create_v41_graph_lint_exemptions.
extension_sql_file!(
    "../v42-unmined-sources.sql",
    name = "create_v42_unmined_sources",
    requires = ["create_v41_graph_lint_exemptions"],
);

// v43-fact-edges.sql — brain v5 P0 (the schema). Adds stewards.fact_edges, the
// bi-temporal ASSERTION store the substrate has never had: stewards.edges is a
// current-state slot (UNIQUE (src,dst,kind) + DO UPDATE), so it physically
// cannot say "X was true, then stopped" — the second assertion destroys the
// first. fact_edges gives every assertion its own identity, ingest-time
// (created_at/expired_at) AND event-time (valid_at/invalid_at), a GENERATED
// validity tstzrange + GiST for as-of queries, a partial unique on
// (src,dst,fact_norm) WHERE expired_at IS NULL for exact dedup, invalidated_by
// (which episode refuted this — graphiti has no such link), and fidelity
// verbatim/paraphrase/inferred. Plus junction fact_edge_episodes with the
// supports/invalidates role discriminator, entity columns on nodes
// (labels/summary/name_norm/embedding), and messages.source_valid_at.
// stewards.edges is untouched and stays the current-state adjacency.
// Companion fixes ruled by ticket 003: graph_recall gains a structural path
// guard (signature + defaults restated verbatim — the extension-function lock
// forbids dropping or re-parameterizing it), and import_doc stops blanket-
// DELETEing CITES edges on re-import (now deletes only what is no longer
// cited). ⚠ import_doc is ALSO overlay-re-authored in live
// (overlays/held-live-finals/gospel-core-reauthors.sql, allowlisted in
// parity-check.sh) — the same fix is applied there or live would clobber this.
// Additive and idempotent; no backfill, nothing reads fact_edges until P1.
// Oracle: verify-43-fact-edges.sql (6 checks; negative-tested — it FAILS
// against the pre-v43 chain and against a restored old import_doc).
// requires = create_v42_unmined_sources.
extension_sql_file!(
    "../v43-fact-edges.sql",
    name = "create_v43_fact_edges",
    requires = ["create_v42_unmined_sources"],
);

// v44-fact-edges-dedup-hash.sql — v43's dedup index could not hold real data.
// It indexed the raw fact_norm text, and a real `fact` is a whole line of
// prose: the FIRST real corpus (the P1 memory import, hours later) hit
// "index row size 3216 exceeds btree version 4 maximum 2704". v43's own
// fixture used a short toy string, which was semantically right and
// dimensionally unreal. v44 indexes md5(fact_norm) instead — same exact-dedup
// meaning, 32-byte payload. md5 because it is IMMUTABLE and takes text;
// sha256 is IMMUTABLE but needs convert_to(), which is only STABLE and so
// cannot be indexed. ⚠ Callers must now write
// ON CONFLICT (src, dst, md5(fact_norm)) WHERE expired_at IS NULL.
// Oracle: verify-44-fact-edges-dedup-hash.sql (pins the SIZE case).
// requires = create_v43_fact_edges.
extension_sql_file!(
    "../v44-fact-edges-dedup-hash.sql",
    name = "create_v44_fact_edges_dedup_hash",
    requires = ["create_v43_fact_edges"],
);

// v45-fact-recall.sql — brain v5 P2: bi-temporal associative recall over
// fact_edges (as_of belief-set reconstruction, sqrt-degree normalization,
// evidence closure). Registered late: v45–v48 were tracked but absent from
// this registry, so migrate.sh silently stopped at v44 on any clean clone —
// found by threadchip's test bench 2026-08-09 (the drift the live DB masked,
// because fermion had them applied by hand).
extension_sql_file!(
    "../v45-fact-recall.sql",
    name = "create_v45_fact_recall",
    requires = ["create_v44_fact_edges_dedup_hash"],
);

// v46-cache-discipline.sql — byte-stable prompt prefixes (the stable-first
// law) + the prefix_stability_check oracle. 30 days of cost_events showed 0
// cache_read_tokens on every provider; the §5 pressure line's live token
// count in the system prompt invalidated llama-server and cloud prompt
// caches on every tools-on dispatch (~78% of input spend avoidable).
// Oracle: verify-46-prefix-stability.sql (red pre-v46, green post).
extension_sql_file!(
    "../v46-cache-discipline.sql",
    name = "create_v46_cache_discipline",
    requires = ["create_v45_fact_recall"],
);

// v47-judge-resume-fix.sql — restores the es7.4 resume tail the v27
// re-author silently dropped ("byte-identical except extracted_by" was not):
// judge-gated parent turns wedged in_progress forever once a brief landed.
extension_sql_file!(
    "../v47-judge-resume-fix.sql",
    name = "create_v47_judge_resume_fix",
    requires = ["create_v46_cache_discipline"],
);

// v48-window-clamp.sql — every budget layer bounded by the model's real
// context window (LEAST(value, floor(window * 0.70))); three local runs
// composed past n_ctx and 400d because stage/agent budgets returned early
// and local seats had NULL context_window.
// Oracle: verify-48-window-clamp.sql.
extension_sql_file!(
    "../v48-window-clamp.sql",
    name = "create_v48_window_clamp",
    requires = ["create_v47_judge_resume_fix"],
);

// v49-memory-lanes.sql — brain v5: three independent mountains. origin_box on
// nodes and fact_edges, FORCED by trigger (a caller cannot claim another
// seat's lane), plus fact_recall_laned — same walk, same sqrt(deg)
// normalization, own lane ordered first at equal relevance, nothing filtered.
// Ruled mandatory after both remote boxes independently asked for attribution.
// Oracle: verify-49-memory-lanes.sql — lane_check() plus the two properties a
// static check cannot prove (unforgeability, per-caller reordering).
extension_sql_file!(
    "../v49-memory-lanes.sql",
    name = "create_v49_memory_lanes",
    requires = ["create_v48_window_clamp"],
);

// v50-lane-write-path.sql — brain_add / brain_amend, guarded. From the seats'
// spec: lane-first read is only safe because correction is inline, so the
// write path refuses sibling-correction (subject-collision detector, override
// with p_force) and refuses amending another box's lane (surface-first).
// Fermion's lane stays file-backed; this is for the record-native remote
// lanes. Oracle: verify-50 (collision refusal, force override, cross-lane
// amend refusal, strike-in-place).
extension_sql_file!(
    "../v50-lane-write-path.sql",
    name = "create_v50_lane_write_path",
    requires = ["create_v49_memory_lanes"],
);

// v51-write-path-hardening.sql — the sol-p0-release-batch (2026-08-11), every
// defect first reproduced live on a virgin cluster at HEAD (red-run evidence
// in .spec/reviews/). brain_add serializes its collision domain (advisory
// xact locks on ref + normalized title, recheck under the lock); brain_amend
// locks the identity row FOR UPDATE before reading (concurrent corrections
// both survive); p_force operator-only; origin_box immutable (BEFORE UPDATE
// rejection trigger — the enrollment grant includes UPDATE, so INSERT-only
// forcing was rewritable history); brain_selftest_reap + fact_recall_laned
// revoked from PUBLIC; fact_recall_mine derives the caller's lane from
// session_user (no lane parameter to abuse); box_for_role/lane_check treat a
// missing house.roster structurally (to_regclass) as the public-install
// posture — the roster is host-private by ruling and never ships, and v49
// reading it unguarded broke every fresh install at its first write.
// Oracles: verify-51 + tests/concurrency-write-path.sql (both red-first).
extension_sql_file!(
    "../v51-write-path-hardening.sql",
    name = "create_v51_write_path_hardening",
    requires = ["create_v50_lane_write_path"],
);

// v52-lane-identity-mode.sql — codex's authority-semantics ruling on v51's
// roster-absence fallback: structural absence is NOT posture (to_regclass is
// mutable state; dropping authority data must not silently downgrade the
// identity function). Posture is a sticky config row lane_identity_mode
// (role_name | roster_required), seeded from roster presence, guarded by
// trigger (no delete, no unknown value, forward-only transition; reverse =
// disable-and-account operator migration). Under roster_required a missing
// roster (table OR schema) fails closed at box_for_role — the shared choke
// point for the stamp trigger, writes, and mine-recall — and lane_check
// reports a red row without raising. Oracles: verify-52 + smoke OK 120c
// (DROP TABLE and DROP SCHEMA reds + recovery, watched fail on v51 first).
extension_sql_file!(
    "../v52-lane-identity-mode.sql",
    name = "create_v52_lane_identity_mode",
    requires = ["create_v51_write_path_hardening"],
);

// v53-posture-guard-hardening.sql — codex's round-3 red on v52: the guard's
// WHEN clause watched the VALUE while the KEY was a door — the posture row
// could be renamed out (and a poisoned row renamed in), and the readers'
// derived default then resurrected the structural fallback v52 removed
// (both renames watched succeeding on the v52 build). v53 pins the key
// (guard fires on either side of an UPDATE, rejects any key change; INSERT
// leg validates a restore), removes the default entirely (missing/invalid
// row fails closed in BOTH postures — post-v52 the row always exists, the
// migration is transactional), validates inherited preseed rows or aborts,
// and binds every lane_check trigger assertion to its table + enabled
// state. Oracles: verify-53 + smoke OK 120h/120i (red-first on v52).
extension_sql_file!(
    "../v53-posture-guard-hardening.sql",
    name = "create_v53_posture_guard_hardening",
    requires = ["create_v52_lane_identity_mode"],
);

// v54-posture-chooses-source.sql — codex's round-4 red on v53: the mode row
// was validated but not USED — in role_name posture box_for_role still
// consulted an existing roster, so restoring a backup silently changed lane
// derivation with no transition (watched: declared role_name, roster
// created, box_for_role answered). v54 makes posture causal: role_name
// returns NULL unconditionally (roster inert until the explicit flip);
// roster_required requires and queries the roster. Second closure:
// tgenabled <> 'D' accepted replica-only ('R') triggers that never fire in
// origin sessions (watched: ENABLE REPLICA TRIGGER stamp_origin_box,
// lane_check green, next INSERT stamped NULL) — every trigger assertion now
// requires tgenabled IN ('O','A'). Oracles: verify-54 + smoke OK 120/120c
// rework (roster-inert red, flip-switches-source, both red-first on v53).
extension_sql_file!(
    "../v54-posture-chooses-source.sql",
    name = "create_v54_posture_chooses_source",
    requires = ["create_v53_posture_guard_hardening"],
);

// v55-roster-authority.sql — codex's round-5 red on v54: under
// roster_required an active-roster MISS still fell back to the raw role
// name, so an authorized-but-unrostered principal (surviving brain_*
// membership, no active roster row — exactly what a failed enrollment
// leaves) wrote under a fresh lane; and pg_role being non-unique among
// active rows made LIMIT 1 the arbiter of identity (all three watched red).
// v55: under roster_required the roster is the AUTHORITY — host resolves
// fermion, every other caller needs EXACTLY ONE active mapping; zero
// (unenrolled/revoked) or duplicates fail closed at the box_for_role choke
// point. Migration aborts over duplicate active mappings; lane_check gains
// the roster_pg_role_unique audit; the private roster gains a partial
// unique index and enrollment reorders roster→flip→role in one transaction
// (brain-client). role_name posture untouched. Oracles: verify-55 + smoke
// OK 120j/120k (red-first on v54).
extension_sql_file!(
    "../v55-roster-authority.sql",
    name = "create_v55_roster_authority",
    requires = ["create_v54_posture_chooses_source"],
);

// v56-project-metrics.sql — a jsonb `metrics` column on stewards.projects,
// the home for the dark-factory metabolic feed (nightly git w/m/q sweep).
// Foreman ruling: a single current-reading column (overwritten each sweep),
// NOT fact_edges — a rolling instrument reading is not knowledge, and git is
// already the metric's re-derivable history; storing it in the bi-temporal
// store would pollute recall. Each reading carries as_of + source in-blob
// (untimestamped reading = aging-caveat trap). Additive/nullable. Schema
// change → routed to codex. Oracle: virgin-smoke OK 123.
extension_sql_file!(
    "../v56-project-metrics.sql",
    name = "create_v56_project_metrics",
    requires = ["create_v55_roster_authority"],
);

// v57-doc-split-preamble-fix.sql — one line, 28 volumes overdue.
// doc_split_sections appended an UNTYPED literal to a text[]
// (`v_refs := v_refs || 's0'`), so Postgres resolved || as
// anyarray||anyarray and tried to cast 's0' itself to text[]:
// `malformed array literal: "s0"`. The headed loop appends a declared
// text variable and always worked, so ONLY the preamble branch died —
// i.e. every doc with content before its first heading and every plain
// .txt — and it died QUIETLY behind the function's deliberate
// never-raise handler ({"ok":false}, subtransaction rolled back, doc
// left in the pool with zero sections). Unseen since v29 because the
// OK 109 fixture opens with a heading, leaving the s0 branch — a
// section v29's own COMMENT promises — with zero coverage.
// Found by threadchip (chillacks #908); root-caused by basecamp on live
// v55. Sibling sweep clean: the only bare-literal append to an array in
// the extension. Oracle: virgin-smoke OK 125 (red on v56 with exactly
// that error).
extension_sql_file!(
    "../v57-doc-split-preamble-fix.sql",
    name = "create_v57_doc_split_preamble_fix",
    requires = ["create_v56_project_metrics"],
);

// v58-lane-check-remote-read.sql — lane_check(), runnable from the boxes
// whose lanes it is about. Found by nocix (#705): the function was INVOKER
// and reads host-private house.roster, so it died "permission denied for
// schema house" from ANY remote box — meaning nocix and threadchip could
// only take lane correctness on fermion's report of fermion's own run.
// Verify-real-path, broken at fleet scale, on the one check that is about
// everybody. Fix is box_for_role's proven pattern (v49:66): SECURITY
// DEFINER, narrow, SET search_path, REVOKE PUBLIC, GRANT to brain_read
// (brain_absorb inherits). Nothing widens write access to house — the
// function only SELECTs and stays STABLE. Safe because the body is entirely
// global: no current_user, nothing caller-relative, so definer changes who
// may run it and not what it reports — which is precisely why box_for_role
// takes the role as a PARAMETER instead.
//
// BODY IS v55's VERBATIM — the CURRENT one. lane_check is re-authored six
// times in the chain (v49, v51, v52, v53, v54, v55): posture awareness,
// per-table trigger binding, posture-chooses-source, roster authority. The
// first draft of this volume carried v51's, from a grep truncated by
// `head -3`, and reverted v54's "roster is inert under role_name" property;
// virgin-smoke OK 120 caught it. Verified byte-identical against the prosrc
// installed on a live v57 cluster, not against a file a search showed first.
//
// Oracle: virgin-smoke OK 120m, red on v57 with that exact error. It asserts
// the box seat's FULL ordered result set equals the host's, not just a count.
// Boundary: SET ROLE proves EXECUTE + schema privilege as the box role (the
// actual defect) but does not change session_user, so it is not a literal
// remote-session equivalence test. Safe today because this body reads neither
// session_user nor current_user. Two different futures: session-relative
// logic would need a real separate-login harness, while caller identity must
// be passed explicitly (as box_for_role does) or taken from a deliberately
// chosen caller-preserving primitive — never current_user, which inside a
// definer function is the OWNER even from a genuine box login, so no login
// harness would catch that misuse. Design rule, not a test gap.
extension_sql_file!(
    "../v58-lane-check-remote-read.sql",
    name = "create_v58_lane_check_remote_read",
    requires = ["create_v57_doc_split_preamble_fix"],
);

// v59-intent-on-first-call.sql: the first model call of a stage carries the
// item's intent. Found on a second instance (2026-09-25) on
// a fresh install, then confirmed on the live record: first call per
// session carried === Intent === 1/587, every later call 1413/1413.
// work_item_dispatch_stage composed through dry_run_chat and only appended
// the session id to work_items.session_ids in its terminal UPDATE, while
// compose_system_prompt finds the intent through p_session_id =
// ANY(wi.session_ids). One move: the same append, before the compose call.
// Body is otherwise v34's verbatim, taken from the prosrc installed on the
// live v58 cluster. Oracle: virgin-smoke OK 126, red on v58.
extension_sql_file!(
    "../v59-intent-on-first-call.sql",
    name = "create_v59_intent_on_first_call",
    requires = ["create_v58_lane_check_remote_read"],
);

// v60-render-backslash.sql: render_stage_input passed each input value to
// regexp_replace as the replacement string, where "\\" means "\" and "\&"
// means the match, so backslashes in input values (LaTeX, Windows paths)
// reached the model altered. The value's backslashes are now doubled first.
// Oracle: virgin-smoke OK 127, red on v59.
extension_sql_file!(
    "../v60-render-backslash.sql",
    name = "create_v60_render_backslash",
    requires = ["create_v59_intent_on_first_call"],
);

// v61-probe-anthropic-temperature.sql: enqueue_model_probe sent temperature 0,
// which Claude 5.5 rejects with HTTP 400, so healthy Anthropic models were
// recorded unusable. Anthropic-format models are now probed without it.
// Oracle: virgin-smoke OK 128.
extension_sql_file!(
    "../v61-probe-anthropic-temperature.sql",
    name = "create_v61_probe_anthropic_temperature",
    requires = ["create_v60_render_backslash"],
);

// v62-round-one-budget.sql: effective_budget found no model or agent on a
// session's first compose (no chat row yet) and fell through to 64000, so
// compose_messages paged out tools-off prompts behind a result_read banner the
// stage could not follow. Round one now resolves from the work item and stage;
// a tools-off stage is never paged out (over the window it fails by name); and
// each chat enqueue logs its budget and layer. Oracle: virgin-smoke OK 129-131.
extension_sql_file!(
    "../v62-round-one-budget.sql",
    name = "create_v62_round_one_budget",
    requires = ["create_v61_probe_anthropic_temperature"],
);

// v63-spend-cap-timezone.sql: a 'daily' cap counted its day from midnight UTC,
// so an operator budgeting by local days saw it roll over mid-evening.
// provider_spend_caps.tz (default 'UTC') names the zone the day is counted in;
// an unknown name is refused on write. Oracle: virgin-smoke OK 132.
extension_sql_file!(
    "../v63-spend-cap-timezone.sql",
    name = "create_v63_spend_cap_timezone",
    requires = ["create_v62_round_one_budget"],
);

// v64-stage-images.sql: a work item whose input lists images (http(s) URLs or
// base64 data: URIs) has them attached to its stage prompt as image_url parts on
// every chat enqueue; the anthropic translator sends them as image blocks,
// downloading URL images to base64 first. Oracle: virgin-smoke OK 133.
extension_sql_file!(
    "../v64-stage-images.sql",
    name = "create_v64_stage_images",
    requires = ["create_v63_spend_cap_timezone"],
);

// v65-agent-anthropic-options.sql: agents.anthropic_options (output_config and
// thinking only, by CHECK) is copied into every chat the agent makes by a
// work_queue trigger; the anthropic translator puts the two keys on the request,
// and cost_events.notes records them with the thinking tokens. Oracle:
// virgin-smoke OK 134.
extension_sql_file!(
    "../v65-agent-anthropic-options.sql",
    name = "create_v65_agent_anthropic_options",
    requires = ["create_v64_stage_images"],
);

// v66-batch-dispatch.sql: agents.dispatch_mode = 'batch' routes an agent's
// single-shot anthropic-format chats to 'batch_pending'; the leader's batch
// cycle sends them through the Message Batches API and writes each result like
// an immediate chat, with cost_events at the batch rate (stewards.price_factor
// in record_cost_event). Oracle: virgin-smoke OK 135.
extension_sql_file!(
    "../v66-batch-dispatch.sql",
    name = "create_v66_batch_dispatch",
    requires = ["create_v65_agent_anthropic_options"],
);

// v67-max-tokens.sql: chat_post_internal gives every round a max_tokens (the
// body's own, the session's previous round's, or model_capability.max_output_tokens
// capped at 32768 for anthropic format) and records its source; the anthropic
// translator's fallback rises from 4096 to 16384. Oracle: virgin-smoke OK 136.
extension_sql_file!(
    "../v67-max-tokens.sql",
    name = "create_v67_max_tokens",
    requires = ["create_v66_batch_dispatch"],
);

// v69-web-tools-untrusted.sql: is_web_tool names every fetch-md tool (fetch_urls,
// extract_links, fetch_url_raw, fetch_html beside fetch_url), so the untrusted
// web-content wrap and the prompt-injection scan apply to all of them. Found
// 2026-10-16 on an instance at c3890d3. The file's own DO block is the check.
extension_sql_file!(
    "../v69-web-tools-untrusted.sql",
    name = "create_v69_web_tools_untrusted",
    requires = ["create_v67_max_tokens"],
);

// v70-inline-handles-off.sql: the [ctx:handle] label leaves the message. A model
// on a long session learned to answer with nothing but its own label (2026-10-17);
// config context_inline_handles (none by default) governs the inline prefix, and
// the pressure notice lists each handle with its role and an excerpt instead.
// Oracle: virgin-smoke OK 137; extension/verify-70-inline-handles.sql on a live record.
extension_sql_file!(
    "../v70-inline-handles-off.sql",
    name = "create_v70_inline_handles_off",
    requires = ["create_v69_web_tools_untrusted"],
);

// v71-per-turn-rounds.sql: a chat's tool rounds count from the session's latest
// user message, so a long-running chat session keeps its tools on every turn
// instead of being forced to answer once its lifetime count passes the cap; the
// soft-notice and rest markers apply per turn too.
// Oracle: virgin-smoke OK 138; extension/verify-71-per-turn-rounds.sql on a live record.
extension_sql_file!(
    "../v71-per-turn-rounds.sql",
    name = "create_v71_per_turn_rounds",
    requires = ["create_v70_inline_handles_off"],
);

// v72-cache-ttl.sql: agents.anthropic_options.cache_ttl ({"prefix","tail"}, 5m or 1h)
// sets the prompt-cache lifetimes the anthropic translator marks (a 5m prefix
// before a 1h tail refused by CHECK); config anthropic_cache_ttl is the instance
// default; cost_events.cache_write_1h_tokens prices the 1-hour writes at
// model_pricing.cache_write_1h_micro_per_mtok. Oracle: virgin-smoke OK 139.
extension_sql_file!(
    "../v72-cache-ttl.sql",
    name = "create_v72_cache_ttl",
    requires = ["create_v71_per_turn_rounds"],
);

// v73-instance-defaults.sql: defaults an instance should not have to override.
// config role_default answers a core role with no alias member (and an unmapped
// role is refused by name in dispatch_chat_turn); the watchman starts off on an
// install that never ran a pass; model_capability.accepts_temperature drops a
// chat's temperature for a model that refuses one; config chat_default_family
// replaces work-item-chat as chat_agent_family's fallback. Oracle: virgin-smoke OK 140.
extension_sql_file!(
    "../v73-instance-defaults.sql",
    name = "create_v73_instance_defaults",
    requires = ["create_v72_cache_ttl"],
);

// v74-soft-cap-notice.sql: the soft-cap notice's wording is a setting:
// agents.soft_cap_notice, else config soft_cap_notice, else the classic text
// (byte for byte); 'stretch' ends a stretch of steps, not the task, for a model
// that a harness runs in several chains. Oracle: virgin-smoke OK 141.
extension_sql_file!(
    "../v74-soft-cap-notice.sql",
    name = "create_v74_soft_cap_notice",
    requires = ["create_v73_instance_defaults"],
);

// v75-lore-merge.sql: one thing, one entity. world_entity_lookup resolves a name
// the same way every time (edge_upsert, lore_entity, lore_neighbors use it);
// world_entity_merge folds duplicates (relationships moved, names kept as aliases);
// world_entity_delete takes a kind; the lore_merge and lore_forget tools ship
// inactive. No schema change. Oracle: virgin-smoke OK 142.
extension_sql_file!(
    "../v75-lore-merge.sql",
    name = "create_v75_lore_merge",
    requires = ["create_v74_soft_cap_notice"],
);

// v76-permission-default.sql: tool_permission's fallback is a setting:
// agent_family_defaults.tool_default, else config tool_permission_default, else
// allow (unchanged when unset). Explicit agent_tool_perms rules still win.
// Oracle: virgin-smoke OK 143.
extension_sql_file!(
    "../v76-permission-default.sql",
    name = "create_v76_permission_default",
    requires = ["create_v75_lore_merge"],
);

// v77-tokens-prompt.sql: messages.tokens_prompt, the whole prompt a call billed
// (Anthropic: input + cache_creation + cache_read; elsewhere prompt_tokens), and
// session_status.total_tokens_prompt. tokens_in and the cost path unchanged.
// Oracle: bgworker tokens_prompt_tests, virgin-smoke OK 144.
extension_sql_file!(
    "../v77-tokens-prompt.sql",
    name = "create_v77_tokens_prompt",
    requires = ["create_v76_permission_default"],
);

// v78-long-context-card.sql: model_pricing.long_context_from_tokens and the long_*
// card; compute_cost prices a request over the line entirely at the long card and
// says so (long_context), record_cost_event notes long_context=1.
// Oracle: virgin-smoke OK 145.
extension_sql_file!(
    "../v78-long-context-card.sql",
    name = "create_v78_long_context_card",
    requires = ["create_v77_tokens_prompt"],
);

// v79-probe-loaded-only.sql: a probe the background worker skipped (the model
// was not loaded on a server that loads models on demand) moves the model to
// the back of the due queue without marking it unusable; the worker side is
// chat()'s probe pre-check in bgworker.rs. Oracle: virgin-smoke OK 146.
extension_sql_file!(
    "../v79-probe-loaded-only.sql",
    name = "create_v79_probe_loaded_only",
    requires = ["create_v78_long_context_card"],
);

// ---------------------------------------------------------------------------
// Diagnostic SQL functions
// ---------------------------------------------------------------------------

/// Build version of the extension. First sanity check from step 1.
#[pg_extern]
fn version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}

/// pgrx version this extension was compiled against.
#[pg_extern]
fn pgrx_version() -> &'static str {
    "0.18.0"
}

/// Enqueue a work item. Returns the new row's id.
///
/// `kind` is a free-form string the worker uses to dispatch (e.g.
/// "echo", "embed", "chat"). `provider` is the friendly id of a
/// provider in the registry (e.g. "ollama", "lm_studio", "opencode_go",
/// or "echo" for the stub). `payload` is jsonb passed to the provider.
#[pg_extern]
fn enqueue(kind: &str, provider: &str, payload: pgrx::JsonB) -> i64 {
    Spi::get_one_with_args::<i64>(
        "INSERT INTO stewards.work_queue (kind, provider, payload) \
         VALUES ($1, $2, $3) RETURNING id",
        &[kind.into(), provider.into(), payload.into()],
    )
    .expect("INSERT returned a row")
    .expect("id is non-null")
}

/// List the providers the substrate can dispatch to: the env registry the
/// postmaster loaded at boot UNIONED with the 88 credential overlay
/// (wizard-added providers in stewards.config + stewards.credentials — a DB
/// row wins on name collision, so a rotated key reads as configured). Alias
/// resolution gates on this via provider_is_loaded(), which is what makes a
/// wizard-added provider live with no restart.
/// Returns one row per provider; **never returns the API key**.
#[pg_extern]
fn providers_loaded() -> TableIterator<
    'static,
    (
        name!(name, String),
        name!(base_url, String),
        name!(default_model, String),
        name!(kind, String),
        name!(has_api_key, bool),
    ),
> {
    let providers = crate::providers::merged_summaries_spi();

    TableIterator::new(providers.into_iter().map(|p| {
        (p.name, p.base_url, p.default_model, p.kind, p.has_api_key)
    }))
}

/// The honest pg-side check behind the wizard's "is this key live HERE?"
/// badge: fetch the named credential's ciphertext and attempt the same
/// AES-256-GCM decryption dispatch will do. Returns 'ok' or the error text —
/// NEVER the plaintext (which is dropped on the floor here). The Go cockpit
/// verifying a key proves the key works against the provider; only this
/// proves the Postgres process can decrypt it (same STEWARDS_MASTER_KEY).
#[pg_extern]
fn credential_decrypt_check(name: &str) -> String {
    let ct: Option<Vec<u8>> = match Spi::get_one_with_args::<Vec<u8>>(
        "SELECT secret_encrypted FROM stewards.credentials WHERE name = $1",
        &[name.into()],
    ) {
        Ok(v) => v,
        Err(_) => None, // no row (get_one errors on zero rows) or pre-88 chain
    };
    let Some(ct) = ct else {
        return format!("no credential named '{}'", name);
    };
    match crate::providers::decrypt_secret(&ct) {
        Ok(_plaintext_dropped) => "ok".to_string(),
        Err(e) => e,
    }
}

/// Synchronously embed `text` and return the raw vector (the caller casts
/// `::vector`). This is the query-time embedding primitive the substrate lacked:
/// `doc_search`/`pool_search` are full-text and `doc_similar` uses *precomputed*
/// edges, so nothing could embed an arbitrary query at search time. With this, a
/// hybrid full-text + semantic search becomes pure SQL over any embedded table —
/// realized in 71 (`world_entity_hybrid`, `doc_search_hybrid`) as real
/// Reciprocal Rank Fusion (RRF, Σ 1/(k+rank), k=60).
///
/// Resolution: `provider` (else `stewards.config 'embed_provider'`), `model`
/// (else the provider's default), `dimensions` (default 768 = nomic; pass 1536
/// for Vertex gemini-embedding). `dimensions` is REQUESTED of the provider (sent
/// as the OpenAI-compat `dimensions` field, which MRL models honor) — not merely
/// validated — so one MRL model can serve multiple widths. The provider is
/// resolved in THIS backend,
/// preferring the postmaster-inherited `PROVIDER_REGISTRY` and falling back to
/// parsing env on demand (covers a not-preloaded backend).
///
/// **Latency:** blocks the backend for one embeddings round-trip (~100-500ms, up
/// to 120s on a cold local model). Fine for interactive search; bulk embedding
/// keeps the async work-queue path (`stewards.enqueue('embed', ...)`).
#[pg_extern]
fn embed_query(
    text: &str,
    provider: default!(Option<&str>, "NULL"),
    model: default!(Option<&str>, "NULL"),
    dimensions: default!(i32, 768),
) -> Vec<f32> {
    match embed_query_impl(text, provider, model, dimensions) {
        Ok(v) => v,
        Err(e) => error!("embed_query: {}", e),
    }
}

/// Resolve a provider by name in a backend: the 88 credential overlay first
/// (a wizard-added provider or rotated key must win), then the registry the
/// postmaster set in `_PG_init` (inherited via fork), else parse env on
/// demand and memoize it for this backend.
fn resolve_embed_provider(name: &str) -> Result<crate::providers::Provider, String> {
    // Backend context — SPI is already legal here (we're inside a pg_extern).
    match crate::providers::merged_provider_spi(name) {
        Ok(Some(p)) => return Ok(p),
        Ok(None) => {}
        Err(e) => return Err(e),
    }
    if let Some(reg) = PROVIDER_REGISTRY.get() {
        if let Some(p) = reg.providers.iter().find(|p| p.name == name) {
            return Ok(p.clone());
        }
    }
    static FALLBACK: std::sync::OnceLock<crate::providers::ProviderRegistry> =
        std::sync::OnceLock::new();
    let reg = FALLBACK.get_or_init(crate::providers::ProviderRegistry::from_env);
    reg.providers
        .iter()
        .find(|p| p.name == name)
        .cloned()
        .ok_or_else(|| format!("unknown embed provider: {}", name))
}

fn embed_query_impl(
    text: &str,
    provider: Option<&str>,
    model: Option<&str>,
    dimensions: i32,
) -> Result<Vec<f32>, String> {
    let provider_name: String = match provider {
        Some(p) if !p.is_empty() => p.to_string(),
        _ => Spi::get_one::<String>("SELECT stewards.config_get_text('embed_provider', NULL)")
            .map_err(|e| format!("read config 'embed_provider': {}", e))?
            .ok_or_else(|| {
                "no embed provider: pass a provider arg or set stewards.config 'embed_provider'"
                    .to_string()
            })?,
    };
    let prov = resolve_embed_provider(&provider_name)?;
    let model_name: String = match model {
        Some(m) if !m.is_empty() => m.to_string(),
        _ => prov.default_model.clone(),
    };
    let dims = if dimensions > 0 { dimensions } else { 768 };
    crate::bgworker::embed_one(&prov, text, &model_name, dims)
}

// ---------------------------------------------------------------------------
// Module-split breadcrumbs (Phase 3c.3.6, 2026-05-08):
//   - Provider registry types + ResolverConfig → providers.rs
//   - WorkOutcome enum → types.rs
//   - _PG_init + bgworker tick loop + dispatch/embed/chat → bgworker.rs
//   - resolve_ref + tool_dispatch + exec_* helpers → tools.rs
// ---------------------------------------------------------------------------


// ---------------------------------------------------------------------------
// Tests (run with `cargo pgrx test`)
// ---------------------------------------------------------------------------
// (audit-synthesis-2026-07 §II: a stale `mod tests` hardcoding
// `stewards.version()` == "0.1.0" lived here — dead code, never run by CI
// (no `cargo pgrx test` step exists in .github/workflows/ci.yml), and stale
// against Cargo.toml's actual version. Deleted rather than bumped in place —
// a hardcoded-version assertion drifts every release; if pg_test coverage of
// `version()` is wanted again, assert it equals `env!("CARGO_PKG_VERSION")`,
// not a literal.)

#[cfg(test)]
pub mod pg_test {
    pub fn setup(_options: Vec<&str>) {}

    pub fn postgresql_conf_options() -> Vec<&'static str> {
        // For `cargo pgrx test` the bgworker needs to be preloaded.
        vec!["shared_preload_libraries='pg_ai_stewards'"]
    }
}
