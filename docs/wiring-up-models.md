# Wiring up models

The substrate dispatches model calls through **providers** (an OpenAI-compatible
HTTP endpoint + key) and a **model catalog** (what models exist, whether they're
usable, and what they cost). This page gets you from a fresh install to "agents
can actually call a model," with four concrete examples — including free ones so
you can try the harness with zero spend.

## The easy path: the in-app setup wizard

Everything below still works, but you no longer need it for the common case.
Put ONE variable in `.env` before bringing the stack up:

```
STEWARDS_MASTER_KEY=<openssl rand -base64 32>
```

then open the UI → **Providers & models**. The wizard does the rest: pick a
preset (opencode zen / gemini / LM Studio / …), paste a key, and Save —
the key is **tested on save** (a live `GET /models`), AES-256-GCM encrypted
into `stewards.credentials` (never echoed back; the API exposes only an
`is_set` boolean), and it **dispatches immediately — no restart**. From the
model list that comes back you assign the role aliases (reason / ingest /
critic / vision), set optional prices, and give the provider a **daily budget**
(opencode zen defaults to $5/day — enough to run Claude sonnet with a ceiling).
A per-row `pg ✓` badge confirms the Postgres dispatcher itself can decrypt the
key (`stewards.credential_decrypt_check`), not just the cockpit.

Precedence: a wizard-stored credential **wins** over an env var of the same
provider name, so the wizard is also how you rotate a key without touching
`.env`. Keyless local providers (LM Studio) need no master key — dials only.

## The two pieces

1. **Providers** are bootstrapped from environment variables at Postgres
   startup (read once by the in-database bgworker). The pattern is:

   ```
   STEWARDS_PROVIDER_<NAME>_BASE_URL=https://...      # required
   STEWARDS_PROVIDER_<NAME>_API_KEY=sk-...            # omit for keyless/local
   STEWARDS_PROVIDER_<NAME>_DEFAULT_MODEL=some-model  # optional
   STEWARDS_PROVIDER_<NAME>_KIND=openai               # openai (default) | anthropic
   ```

   `<NAME>` becomes the lowercased provider id (e.g. `OPENCODE_ZEN` →
   `opencode_zen`). Put these in your `.env` (the pg service reads it). Confirm
   what loaded: `SELECT * FROM stewards.providers_loaded();`

2. **The model catalog** lives in two tables you seed with SQL:
   - `stewards.model_capability` — `(provider, model, usable, supports_streaming,
     api_format)`. The substrate auto-probes models via the real dispatch path and
     flips `usable` if a model doesn't actually stream; you can also seed it.
   - `stewards.model_pricing` — `(provider, model, input_micro_per_mtok,
     output_micro_per_mtok)`. Feeds the cost buckets + per-work-item caps. Prices
     are in micro-dollars per million tokens (so `$0.95/Mtok` = `950000`).

   A ready-to-edit catalog is in [`examples/models.sql`](../examples/models.sql) —
   import it, then trim to the models you actually use.

## Four ways to get a model (free → paid → local)

### A. opencode zen — free models out of the gate
[opencode](https://opencode.ai) zen serves several models, including free ones
(e.g. `deepseek-v4-flash-free`). Great for trying the substrate at $0.

```
STEWARDS_PROVIDER_OPENCODE_ZEN_BASE_URL=https://opencode.ai/zen/v1
STEWARDS_PROVIDER_OPENCODE_ZEN_API_KEY=<your opencode key>
STEWARDS_PROVIDER_OPENCODE_ZEN_DEFAULT_MODEL=deepseek-v4-flash-free
```
zen also fronts the Claude family (haiku/sonnet/opus) and others — see the
catalog. Set a low-cost default and let pipelines escalate to stronger models.

### B. opencode go — the subscription tier
The go subscription fronts kimi / qwen / glm / minimax / deepseek (`/zen/go/v1`).
This is the workhorse tier for code + research pipelines.

```
STEWARDS_PROVIDER_OPENCODE_GO_BASE_URL=https://opencode.ai/zen/go/v1
STEWARDS_PROVIDER_OPENCODE_GO_API_KEY=<your opencode key>
STEWARDS_PROVIDER_OPENCODE_GO_DEFAULT_MODEL=kimi-k2.6
```

### C. Google Gemini — your own API key
Gemini exposes an OpenAI-compatible endpoint, so it slots in the same way:

```
STEWARDS_PROVIDER_GOOGLE_GEMINI_BASE_URL=https://generativelanguage.googleapis.com/v1beta/openai
STEWARDS_PROVIDER_GOOGLE_GEMINI_API_KEY=<your AI Studio key>
STEWARDS_PROVIDER_GOOGLE_GEMINI_DEFAULT_MODEL=gemini-2.5-flash
```
Get a key from Google AI Studio. (Free-quota terms vary and are often tied to
specific surfaces/models — check current limits before relying on "free.")

**Vertex variant — NO-TRAIN (work-confidential).** An AI-Studio key trains on your
data. A paid **Vertex** service account does not — and the substrate mints its
rotating OAuth token itself (no proxy) via the `google_sa` auth mode, so Gemini
drives the agentic tool loop directly. Drop the SA json on the host (mounted
read-only into pg by `docker-compose.gemini-vertex.yaml`) and register:

```
STEWARDS_PROVIDER_GOOGLE_VERTEX_KIND=openai
STEWARDS_PROVIDER_GOOGLE_VERTEX_BASE_URL=https://aiplatform.googleapis.com/v1/projects/<PROJECT>/locations/global/endpoints/openapi
STEWARDS_PROVIDER_GOOGLE_VERTEX_AUTH=google_sa
STEWARDS_PROVIDER_GOOGLE_VERTEX_CREDENTIALS_FILE=/secrets/gemini-sa.json
STEWARDS_PROVIDER_GOOGLE_VERTEX_DEFAULT_MODEL=google/gemini-3.1-pro-preview
GEMINI_SA_FILE=/host/path/to/gemini-sa.json
```
Model ids carry the `google/` publisher prefix; the provider name is
`google_vertex`. The private key, JWT, and access token are never logged
(`providers_loaded` reports `has_api_key=false`; the startup log shows
`auth=google_sa`). Bring the stack up with `-f docker-compose.gemini-vertex.yaml`.
Full bring-up + role-alias seeding: [`docs/rich-chat-and-artifacts.md`](rich-chat-and-artifacts.md).

### D. LM Studio — fully local, no key, no spend
Run a model locally in [LM Studio](https://lmstudio.ai) (its server listens on
`:1234`). From inside the compose network, the host is `host.docker.internal`:

```
STEWARDS_PROVIDER_LM_STUDIO_BASE_URL=http://host.docker.internal:1234/v1
STEWARDS_PROVIDER_LM_STUDIO_DEFAULT_MODEL=qwen/qwen3.6-27b
# no API key
```
Local models price at $0/Mtok. Note: some local reasoning models always emit
thinking — give them a generous per-call `max_tokens` or the answer can get
truncated.

LM Studio loads a model on demand to answer a request for it, so the nightly
auto-probe tests an LM Studio model only when LM Studio already has it loaded
(v79): the worker reads `GET /api/v0/models` beside the `/v1` base first, and
when the model is not listed as loaded, or the list cannot be read, it finishes
the probe as skipped, sends nothing, and moves the model to the back of the due
queue without changing its verdict. This is on by default for the provider
named `lm_studio`, and `STEWARDS_PROVIDER_<NAME>_PROBE_LOADED_ONLY=0` turns it off.
`=1` turns it on for another provider, but the state read is LM Studio's own
`GET /api/v0/models`: on a server that does not answer it the same way, the read
fails and every probe of that provider is skipped, so there `=1` means "never
probe". The read sends no API key, so with LM Studio's require-API-key setting on,
every probe is skipped as `answered HTTP 401`, which shows in `probe_detail`.

## Model aliases & free-first fallback

A pipeline stage normally names a concrete `provider` + `model`. But the same
logical model often lives on several providers with different ids — opencode_go
calls it `kimi-k2.6`, NVIDIA calls it `moonshotai/kimi-k2.6` — and you may want a
free provider first with a paid fallback. `stewards.model_aliases` ties them
together:

```sql
INSERT INTO stewards.model_aliases (alias, provider, provider_model, priority) VALUES
  ('kimi', 'nvidia',      'moonshotai/kimi-k2.6', 0),   -- free, tried first
  ('kimi', 'opencode_go', 'kimi-k2.6',            1);   -- paid fallback
```

Now a stage can request `"model": "kimi"` (drop the `provider` — the alias picks
it). At dispatch the alias resolves to its lowest-`priority` member that is
**configured** (present in `providers_loaded()`), **usable**, and **under its
spend cap** — so an unconfigured / over-cap / probe-failed member is skipped and
the next one is used. Pick an alias name that is *not* a real model id so it
never collides with a literal model.

## Private intents & train-on-data routing

Free public tiers (NVIDIA, opencode zen's free models) **train on submitted
data**. Flag them so a private line never reaches them:

```sql
UPDATE stewards.model_capability SET trains_on_data = true
 WHERE provider = 'nvidia';                 -- and the zen *-free models
UPDATE stewards.intents SET file_private = true WHERE slug = 'my-private-intent';
```

A `file_private` intent's dispatch then drops train-on-data alias members (and
**refuses** a literal train-on-data resolution) — its work routes to paid
no-train providers automatically. The escape hatch is per stage: mark a stage
`"public_io": true` when its inputs/outputs are public even under a private
intent (a "gather public info" stage), and it stays free-eligible while the
analysis / steward / critic stages stay no-train.

## Keeping prices current

`examples/models.sql` is a **snapshot** — model lineups and prices change. The
authoritative source is each provider's own `/models` endpoint and pricing page
(for opencode: `GET <base_url>/models` lists what your key can reach). A good
agent task: periodically fetch the provider's model list, diff it against
`model_capability`/`model_pricing`, and propose updates. Treat the seeded prices
as estimates that feed the cost-cap math, not a bill.

## Verify it works

```sql
SELECT * FROM stewards.providers_loaded();          -- providers env loaded?
SELECT provider, model, usable FROM stewards.model_capability ORDER BY 1,2;
SELECT stewards.enqueue_model_probe('<provider>', '<model>');  -- real-path probe
```
The probe dispatches a real streamed call and records whether the model is
usable — the honest check, not a config guess.
