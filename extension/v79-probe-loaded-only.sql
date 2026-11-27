-- =====================================================================
-- v79: a probe never loads a model onto the card.
-- =====================================================================
-- The nightly auto-probe (enqueue_due_model_probes on each watchman pass) sends a tiny chat to every priced model
-- not probed in seven days. LM Studio loads a model on demand to answer a request for it, so a probe of a model that
-- was not loaded put a 27B model onto the GPU in the evening and took 16 GB of host memory (2026-11-26), ending
-- other work on the card. The fix, chosen by the operator: test only models that are already loaded.
--
-- The background worker now asks, before it sends a probe to a provider whose probes may only run on a loaded model
-- (the provider named lm_studio by default; STEWARDS_PROVIDER_<NAME>_PROBE_LOADED_ONLY=1 or 0 turns it on or off for
-- any provider), for the server's own model states: LM Studio's GET /api/v0/models beside the /v1 base. When the
-- model is not listed as loaded, or the states cannot be read, the worker finishes the probe as done with
-- result {"probe_skipped": "<why>"} and sends nothing to the model. A probe still ends as done or error, so the
-- in-flight dedup in enqueue_due_model_probes and every status check stay as they are.
--
-- trigger_resolve_model_probe (re-authored from v32, verbatim but for the skip block and four dashes in v32's text,
-- three in comments and one in the ok detail string, written as other punctuation) records a skipped probe as
-- last_probed_at = now(), probe_detail 'auto-probe skipped: <why>', probed_via 'auto-probe-skip', and leaves usable
-- and supports_streaming untouched, so the model goes to the back of the due queue without being marked unusable.
-- A model with no row yet gets one with usable's default, the same assumption as having no row. Oracle:
-- virgin-smoke OK 146, and the worker's loaded_state / lm_studio_state_url / parse_loaded_only unit tests.
-- Idempotent.
-- =====================================================================

CREATE OR REPLACE FUNCTION stewards.trigger_resolve_model_probe()
RETURNS trigger LANGUAGE plpgsql AS $FN$
DECLARE
    v_provider   text;
    v_model      text;
    v_session    text;
    v_content    text;
    v_finish     text;
    v_tool_calls jsonb;
    v_has_tools  boolean;
    v_usable     boolean;
    v_detail     text;
    v_api_format text;
    v_stream_ok  boolean;
BEGIN
    v_provider := NEW.payload -> '_probe' ->> 'provider';
    v_model    := NEW.payload -> '_probe' ->> 'model';
    v_session  := NEW.payload ->> 'session_id';

    -- v79: a probe the background worker skipped (the model was not loaded on a server that loads models on demand,
    -- or the server's model states could not be read) ran no request, so it says nothing about the model. It moves
    -- the model to the back of the due queue and leaves usable and supports_streaming as they were.
    IF NEW.status = 'done' AND NEW.result ? 'probe_skipped' THEN
        v_detail := 'auto-probe skipped: ' || left(COALESCE(NEW.result ->> 'probe_skipped', '(no reason given)'), 240);
        INSERT INTO stewards.model_capability (provider, model, last_probed_at, probe_detail, probed_via)
        VALUES (v_provider, v_model, now(), v_detail, 'auto-probe-skip')
        ON CONFLICT (provider, model) DO UPDATE
        SET last_probed_at = now(),
            probe_detail   = EXCLUDED.probe_detail,
            probed_via     = 'auto-probe-skip',
            updated_at     = now();
        RAISE NOTICE 'auto-probe skipped: %/% (%)', v_provider, v_model, v_detail;
        RETURN NEW;
    END IF;

    -- v32 (#359): which gateway shape this probe ran. The probe body declares
    -- stream:true for every format; openai-format is the path the "Console Go
    -- waves" rejection lives on, so its usable verdict is the streaming verdict.
    v_api_format := COALESCE(
        NEW.payload ->> 'api_format',
        (SELECT api_format FROM stewards.model_capability
          WHERE provider = v_provider AND model = v_model),
        'openai');

    IF NEW.status = 'error' THEN
        -- #item2 + v32: a tool-bearing STREAMING request that 400s/5xxs, or whose
        -- SSE stream carries an error event (the "may not exist / no access"
        -- rejection), lands here; the probe's whole point is to make the
        -- streaming-path failure visible. Streaming did NOT work.
        v_usable    := false;
        v_stream_ok := false;
        v_detail := 'auto-probe (streaming): dispatch error: '
                    || left(COALESCE(NEW.error, '(no error text)'), 240);
    ELSE
        -- done: did the tool-bearing STREAMING request produce a usable response?
        -- Read the last assistant message. Success = real prose content OR a valid
        -- tool call (auto tool_choice yields empty content + a tool_calls array,
        -- still a dispatchable streamed response). A bare/empty reply fails the
        -- content floor and, absent a tool call, is marked unusable.
        SELECT content, finish_reason, tool_calls
          INTO v_content, v_finish, v_tool_calls
          FROM stewards.messages
         WHERE session_id = v_session AND role = 'assistant'
         ORDER BY id DESC LIMIT 1;

        v_has_tools := v_tool_calls IS NOT NULL
                       AND jsonb_typeof(v_tool_calls) = 'array'
                       AND jsonb_array_length(v_tool_calls) > 0;

        -- The streaming path produced a usable response.
        v_stream_ok := length(trim(COALESCE(v_content, ''))) >= 16 OR v_has_tools;
        v_usable    := v_stream_ok;
        IF v_usable THEN
            v_detail := format('auto-probe (streaming): ok: %s content chars%s, finish=%s',
                               length(COALESCE(v_content, '')),
                               CASE WHEN v_has_tools
                                    THEN format(' + %s tool_call(s)', jsonb_array_length(v_tool_calls))
                                    ELSE '' END,
                               COALESCE(v_finish, '(null)'));
        ELSE
            v_detail := format('auto-probe (streaming): no usable output (%s content chars, no tool_calls), finish=%s',
                               length(COALESCE(v_content, '')), COALESCE(v_finish, '(null)'));
        END IF;
    END IF;

    -- v32: supports_streaming is now a first-class, honestly-measured signal,
    -- the outcome of a stream:true probe, recorded alongside usable. For
    -- openai-format models usable IS the streaming verdict (a model that only
    -- works non-streaming is not dispatchable, because dispatch always streams).
    INSERT INTO stewards.model_capability
        (provider, model, usable, supports_streaming, last_probed_at, probe_detail, probed_via)
    VALUES
        (v_provider, v_model, v_usable, v_stream_ok, now(), v_detail, 'auto-probe')
    ON CONFLICT (provider, model) DO UPDATE
    SET usable             = EXCLUDED.usable,
        supports_streaming = EXCLUDED.supports_streaming,
        last_probed_at     = now(),
        probe_detail       = EXCLUDED.probe_detail,
        probed_via         = 'auto-probe',
        updated_at         = now();

    RAISE NOTICE 'auto-probe verdict (% streaming): %/% usable=% supports_streaming=% (%)',
        v_api_format, v_provider, v_model, v_usable, v_stream_ok, v_detail;

    RETURN NEW;
END;
$FN$;

COMMENT ON FUNCTION stewards.trigger_resolve_model_probe() IS
'M.4 (#item2 + v32/#359, v79): on a probe work_queue row reaching done/error, records the STREAMING verdict into model_capability. The probe body declares stream:true, so error (incl. an SSE error event / streaming-empty) -> usable=false, supports_streaming=false; done with real prose (>=16 chars) OR a valid tool_call over the stream -> usable=true, supports_streaming=true. For openai-format models usable IS the streaming verdict (dispatch always streams). probed_via=auto-probe. v79: done with result.probe_skipped (the worker sent nothing, e.g. the model was not loaded) -> only last_probed_at and probe_detail move, probed_via=auto-probe-skip, usable and supports_streaming untouched.';
