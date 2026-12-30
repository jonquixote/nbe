//! The mirror audit: this crate and the TypeScript control plane must agree,
//! and both must agree with the spec.
//!
//! Three layers, deliberately:
//!   1. Round-trip every frame through serde, so the Rust types produce the
//!      bytes the spec shows.
//!   2. Audit Rust against the SPEC v0.3.2 Section 16 tables (normative).
//!   3. Audit Rust against `packages/control-plane/src/protocol.ts` directly,
//!      so a divergence between the two implementations fails here even if
//!      both drift from the spec in the same direction.
//!
//! Layer 3 is what makes this crate a mirror rather than a second definition.

use nbe_protocol::*;
use std::collections::BTreeSet;
use std::path::PathBuf;

/// v0.4.46 row 42: one place in trouble and one that is not.
fn stream_places() -> Vec<StreamPlaceLine> {
    let line = |id: &str, state: &str, trouble: Option<&str>, dropped| StreamPlaceLine {
        id: id.into(),
        state: state.into(),
        trouble: trouble.map(str::to_string),
        dropped,
    };
    vec![
        line("youtube", "live", None, 0),
        line("twitch", "reconnecting", Some("refused"), 12),
    ]
}

fn repo_root() -> PathBuf {
    // crates/nbe-protocol -> repo root
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(|p| p.parent())
        .expect("repo root")
        .to_path_buf()
}

fn spec_text() -> String {
    std::fs::read_to_string(repo_root().join("docs/spec.v0.4.md")).expect("spec is readable")
}

fn section_16() -> String {
    let spec = spec_text();
    let start = spec.find("# 16. Command API").expect("Section 16 present");
    let end = spec
        .find("# 17. State machine")
        .expect("Section 17 present");
    spec[start..end].to_string()
}

/// Leading-cell backticked names from the Section 16 tables.
fn spec_commands() -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    for line in section_16().lines() {
        let line = line.trim();
        if !line.starts_with("| `") {
            continue;
        }
        let inner = &line[3..];
        if let Some(end) = inner.find('`') {
            let name = &inner[..end];
            // Skip the Section 16.0 authorization matrix, whose leading cells
            // are command *families* (`ticker.*`), not command names.
            if name.contains('.')
                && !name.contains('*')
                && name.starts_with(|c: char| c.is_ascii_lowercase())
            {
                out.insert(name.to_string());
            }
        }
    }
    out
}

fn spec_error_codes() -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    for line in section_16().lines() {
        let line = line.trim();
        if !line.starts_with("| `E_") {
            continue;
        }
        let inner = &line[3..];
        if let Some(end) = inner.find('`') {
            out.insert(inner[..end].to_string());
        }
    }
    out
}

fn ts_protocol() -> String {
    std::fs::read_to_string(repo_root().join("packages/control-plane/src/protocol.ts"))
        .expect("TypeScript protocol is readable")
}

// ---------------------------------------------------------------------------
// Layer 1: round-trips
// ---------------------------------------------------------------------------

fn round_trip<T>(value: &T)
where
    T: serde::Serialize + serde::de::DeserializeOwned + PartialEq + std::fmt::Debug,
{
    let json = serde_json::to_string(value).expect("serializes");
    let back: T = serde_json::from_str(&json).expect("deserializes");
    assert_eq!(value, &back, "round-trip drifted: {json}");
}

#[test]
fn envelope_and_responses_round_trip() {
    round_trip(&Envelope {
        v: PROTOCOL_VERSION.into(),
        id: "0d9f5c6a-7b8a-4a61-9b0a-5f5a5c8d99ab".into(),
        command: "view.take".into(),
        payload: serde_json::json!({}),
        base_state_version: Some(412),
    });
    round_trip(&Envelope {
        v: PROTOCOL_VERSION.into(),
        id: "0d9f5c6a-7b8a-4a61-9b0a-5f5a5c8d99ab".into(),
        command: "system.status".into(),
        payload: serde_json::json!({}),
        base_state_version: None,
    });
    round_trip(&Response::Ok {
        v: PROTOCOL_VERSION.into(),
        request_id: "req-1".into(),
        state_version: 413,
        data: serde_json::json!({"item": "A1"}),
    });
    round_trip(&Response::Error {
        v: PROTOCOL_VERSION.into(),
        request_id: "req-1".into(),
        state_version: 412,
        error: ErrorBody {
            code: ErrorCode::ForbiddenState,
            message: "No preview item armed.".into(),
        },
    });
}

#[test]
fn envelope_matches_the_spec_5_4_example_byte_for_byte() {
    // The exact JSON from SPEC 5.4 must deserialize, and re-serialize to the
    // same field names. A rename drift here is a wire break.
    let spec_example = serde_json::json!({
        "v": "0.3",
        "id": "0d9f5c6a-7b8a-4a61-9b0a-5f5a5c8d99ab",
        "command": "view.take",
        "payload": {},
        "baseStateVersion": 412
    });
    let parsed: Envelope =
        serde_json::from_value(spec_example.clone()).expect("spec example parses");
    let reserialized = serde_json::to_value(&parsed).expect("serializes");
    assert_eq!(spec_example, reserialized);
}

#[test]
fn render_channel_frames_round_trip() {
    round_trip(&DirectiveFrame {
        v: PROTOCOL_VERSION.into(),
        kind: DirectiveKind::Directive,
        seq: 91,
        state_version: 413,
        command: "view.take".into(),
        target: serde_json::json!({"itemRef": "A1"}),
        payload: serde_json::json!({"transition": "cut"}),
    });
    round_trip(&EngineFrame::AppliedStateVersion {
        v: PROTOCOL_VERSION.into(),
        state_version: 413,
    });
    round_trip(&EngineFrame::ItemEvent {
        v: PROTOCOL_VERSION.into(),
        item_ref: "A1".into(),
        event: ItemEvent::End,
        detail: None,
    });
    round_trip(&EngineFrame::ResyncRequest {
        v: PROTOCOL_VERSION.into(),
        reason: ResyncReason::SeqGap,
    });
    // B1 (SPEC v0.4.7 candidate): both directions sampled with VALUES.
    for direction in [CrossingDirection::Rising, CrossingDirection::Falling] {
        round_trip(&audio_level_crossing(direction));
    }
    // Review4 step 7a: populated, and with every nullable fact null.
    round_trip(&engine_hello());
    round_trip(&EngineFrame::EngineHello {
        v: PROTOCOL_VERSION.into(),
        fields: Box::new(EngineHello {
            master_frame: None,
            package: None,
            view_item: None,
            view_item_start_frame: None,
            preview_item: None,
            visible_overlays: vec![],
            ..*hello_fields()
        }),
    });
    round_trip(&EngineFrame::EngineTelemetry {
        v: PROTOCOL_VERSION.into(),
        ts: 1768000000000.0,
        fields: Box::new(EngineTelemetry {
            master_clock_frame: 54000,
            master_clock_state: Some(MasterClockState::Running),
            dropped_frames_total: 0,
            render_gpu_time_ms: 4.7,
            decode_sessions: 4,
            vram_used_mib: 1830.0,
            texture_cache_used_mib: 512.0,
            stream_buffer_ms: 210.0,
            stream_base_frame: Some(9000),
            stream_delay_ms: Some(7000),
            stream_dumps: Some(1),
            stream_drain_left_ms: Some(4000),
            stream_places: stream_places(),
            record_space_mib: 512000.0,
            master_clock_drift_ms: 0.2,
            fallback_active: false,
            fallback_by: vec!["late".into(), "live:camera:main".into()],
            degradation_rung: 0,
            // SPEC §10.3 (v0.4.7): sampled with values, per the rule below.
            watchdog_trips_total: 3,
            watchdog_clears_total: 2,
            read_ahead_misses_total: 5,
            decode_failures_total: 2,
            unattributable_decode_failures_total: 1,
            quality_profile: Some(QualityProfile::Consumer),
            audio_underruns_total: 3,
            audio_drift_ms: 0.4,
            bus_peak_dbfs: [("master".to_string(), -12.3)].into_iter().collect(),
            record_tap_path: "zeroCopy".into(),
            record_tap_reason: "Table".into(),
            stream_transport_state: "reconnecting".into(),
            record_take: nbe_protocol::RecordTakeLine::failed("disk full"),
            // The device-audio design record, D5 and its amendment: sampled
            // with values, the open device and a show's ceiling.
            audio_device: nbe_protocol::AudioDeviceLine::open("MacBook Pro Speakers", 48_000),
            audio_limiter_ceiling: nbe_protocol::LimiterCeilingLine {
                dbtp: -2.0,
                source: "show".into(),
            },
            // PR A's on-air line, sampled with values: a graphic, the banner,
            // an override and a configured clock on air.
            overlay_state: nbe_protocol::OverlayStateLine {
                overlays: vec!["ol_ticker".into()],
                graphics: vec!["lt-1".into()],
                breaking: true,
                ticker_override_items: 2,
                ticker_source: "manual".into(),
                clocks_configured: vec!["clock_pad".into()],
                preview_item: Some("A2".into()),
                text_prep_misses_total: 0,
            },
            live_inputs: vec![nbe_protocol::LiveInputLine {
                source: "camera:main".into(),
                frames_in: 300,
                frames_overwritten: 2,
                frames_uploaded: 298,
                drawn_seq: 297,
                repeats: 1,
                skips: 0,
                age_ms: 12.5,
                mic: true,
                mic_frames_in: 480_000,
                mic_underrun_frames: 960,
                mic_trimmed_frames: 0,
                lost: true,
            }],
            // v0.4.46 row 28: an open web page, sampled with values.
            browsers: vec![nbe_protocol::BrowserLine {
                browser_id: "web".into(),
                state: "open".into(),
                url: "https://example.com/story".into(),
                title: "A story".into(),
                loading: true,
                can_go_back: true,
                can_go_forward: false,
                filled: true,
                see_through: true,
                controls_shown: true,
                error: Some("No site has that address.".into()),
                sound: Some("heard".into()),
                playing: true,
                restarts: 1,
            }],
            // GUI PR 4: a voice playing, sampled with values.
            soundboard_voices: vec![nbe_protocol::SoundboardVoiceLine {
                playback_id: 4,
                asset_id: "bed_news".into(),
                elapsed_ms: 12_133,
                duration_ms: 60_000,
            }],
            // Board v2 (v0.4.26): the load fields, sampled with values.
            engine_cpu_percent: 37.5,
            frame_work_ms_max: 11.25,
            frame_work_ms_mean: 4.5,
            gpu: Some(nbe_protocol::GpuLine {
                setting: "discrete".into(),
                source: "default".into(),
                adapter: "AMD Radeon Pro 555X".into(),
                kind: "discrete".into(),
            }),
            // v0.4.28: the program's loudness and true peak, with values.
            program_momentary_lufs: -15.25,
            program_short_term_lufs: -16.5,
            program_integrated_lufs: -16.0,
            program_true_peak_dbtp: -1.75,
            // v0.4.29: the master compressor, with values.
            audio_compressor: nbe_protocol::CompressorLine {
                preset: "gentle".into(),
                source: "default".into(),
                threshold_dbfs: -20.0,
                ratio: 2.0,
                knee_db: 6.0,
                attack_ms: 10.0,
                release_ms: 200.0,
                // v0.4.32: the operator's bypass, set, so it round-trips.
                bypassed: true,
            },
            master_compressor_gr_db: 2.5,
            master_spectrum_db: Some(vec![-120.0; 30]),
            // v0.4.30: the master auto-level, with values.
            audio_auto_level: nbe_protocol::AutoLevelLine {
                enabled: true,
                source: "default".into(),
                target_lufs: -23.0,
                gain_db: 1.25,
                // v0.4.39: the target's profile and source, with values.
                profile: Some("broadcast-23".into()),
                target_source: "profile".into(),
            },
            // v0.4.46 row 55: while somebody speaks.
            audio_under_voice: nbe_protocol::UnderVoiceLine {
                depth_db: -14.0,
                now_db: -13.5,
            },
            // v0.4.39: the reading's two answers, set, so they round-trip.
            alert_counts_reading: true,
            autolevel_may_act: true,
            // v0.4.39 row 4: set, so it round-trips.
            view_item_has_audio: Some(true),
            mic_closed: Some(true),
        }),
    });
    round_trip(&PushFrame::StateChange {
        v: PROTOCOL_VERSION.into(),
        state_version: 413,
        changed: vec!["viewItem".into()],
        state: serde_json::json!({}),
    });
    round_trip(&PushFrame::ItemStatus {
        v: PROTOCOL_VERSION.into(),
        item_ref: "C1".into(),
        from: Some("PLAYING".into()),
        to: Some("DONE".into()),
        state_version: 414,
    });
    round_trip(&PushFrame::ItemStatus {
        v: PROTOCOL_VERSION.into(),
        item_ref: "C2".into(),
        from: Some("READY".into()),
        to: None,
        state_version: 415,
    });
}

#[test]
fn command_outcome_wire_names_match_the_control_plane() {
    // SPEC §5.4.1, v0.4.44 row 9: the control plane's frames, verbatim.
    let refused = r#"{"v":"0.3","kind":"commandOutcome","forRequest":"r-1","command":"view.ftb","stateVersion":7,"outcome":"refused","code":"E_DISK","reason":"late","restored":["ftbActive"],"conflicted":[]}"#;
    let frame: PushFrame = serde_json::from_str(refused).unwrap();
    assert_eq!(
        frame,
        PushFrame::CommandOutcome {
            v: "0.3".into(),
            for_request: "r-1".into(),
            command: "view.ftb".into(),
            state_version: 7,
            outcome: "refused".into(),
            code: Some("E_DISK".into()),
            reason: Some("late".into()),
            restored: Some(vec!["ftbActive".into()]),
            conflicted: Some(vec![]),
        }
    );
    round_trip(&frame);
    let applied = r#"{"v":"0.3","kind":"commandOutcome","forRequest":"r-2","command":"view.ftb","stateVersion":8,"outcome":"applied"}"#;
    let frame: PushFrame = serde_json::from_str(applied).unwrap();
    assert_eq!(
        serde_json::to_value(&frame).unwrap(),
        serde_json::from_str::<serde_json::Value>(applied).unwrap(),
        "applied carries none of the refusal's fields"
    );
}

#[test]
fn item_status_wire_names_match_the_control_plane() {
    // SPEC §5.4.1, v0.4.21 row 1: the control plane's frame, verbatim.
    let wire = r#"{"v":"0.3","kind":"itemStatus","itemRef":"C1","from":null,"to":"ARMED","stateVersion":9}"#;
    let frame: PushFrame = serde_json::from_str(wire).unwrap();
    assert_eq!(
        frame,
        PushFrame::ItemStatus {
            v: "0.3".into(),
            item_ref: "C1".into(),
            from: None,
            to: Some("ARMED".into()),
            state_version: 9,
        }
    );
}

#[test]
fn directive_frame_wire_names_match_the_control_plane() {
    // The control plane emits camelCase `stateVersion`; a Rust snake_case slip
    // would parse as a missing field at 3 a.m. on air.
    let frame = DirectiveFrame {
        v: PROTOCOL_VERSION.into(),
        kind: DirectiveKind::Directive,
        seq: 0,
        state_version: 7,
        command: command::RESYNC.into(),
        target: serde_json::json!({}),
        payload: serde_json::json!({}),
    };
    let value = serde_json::to_value(&frame).expect("serializes");
    let obj = value.as_object().expect("object");
    for key in [
        "v",
        "kind",
        "seq",
        "stateVersion",
        "command",
        "target",
        "payload",
    ] {
        assert!(obj.contains_key(key), "directive frame is missing `{key}`");
    }
    assert_eq!(obj["kind"], "directive");
}

#[test]
fn an_unknown_frame_kind_is_a_parse_error_not_a_silent_accept() {
    let bogus = serde_json::json!({ "v": "0.3", "kind": "somethingElse", "stateVersion": 1 });
    assert!(serde_json::from_value::<EngineFrame>(bogus.clone()).is_err());
    assert!(serde_json::from_value::<DirectiveFrame>(bogus).is_err());
}

// ---------------------------------------------------------------------------
// Layer 2: audit against the spec (normative)
// ---------------------------------------------------------------------------

#[test]
fn the_spec_tables_are_parseable() {
    // Guards the two audits below: a parse that silently matches nothing
    // would make them vacuous.
    assert!(
        spec_commands().len() >= 50,
        "parsed only {} commands from Section 16",
        spec_commands().len()
    );
    assert!(
        spec_error_codes().len() >= 15,
        "parsed only {} error codes",
        spec_error_codes().len()
    );
}

#[test]
fn error_registry_matches_the_spec_exactly() {
    let ours: BTreeSet<String> = ErrorCode::ALL
        .iter()
        .map(|c| c.as_str().to_string())
        .collect();
    assert_eq!(ours, spec_error_codes());
}

/// `from_str` is the registry membership test the engine's refusal
/// codes are constrained by (hardening N10 implementation): every
/// registered code parses back from its wire string, an unknown token
/// does not, and the retired `E_INVALID` is not a code at all.
#[test]
fn error_code_from_str_round_trips_and_refuses_unknown() {
    for code in ErrorCode::ALL {
        assert_eq!(
            code.as_str().parse::<ErrorCode>(),
            Ok(*code),
            "{}",
            code.as_str()
        );
    }
    assert!("E_BOGUS_THING".parse::<ErrorCode>().is_err());
    assert!(
        "E_INVALID".parse::<ErrorCode>().is_err(),
        "E_INVALID is retired: Invalid refusals map to E_BAD_PAYLOAD at the engine"
    );
}

#[test]
fn error_code_serialization_matches_as_str() {
    // `as_str` and the serde rename are two hand-written lists of the same
    // thing; keep them from diverging.
    for code in ErrorCode::ALL {
        let json = serde_json::to_string(code).expect("serializes");
        assert_eq!(json, format!("\"{}\"", code.as_str()));
    }
}

#[test]
fn command_surface_matches_the_spec_exactly() {
    let ours: BTreeSet<String> = command::ALL.iter().map(|c| c.to_string()).collect();
    assert_eq!(ours, spec_commands());
    // show.resync is directive-only and must NOT be a client command.
    assert!(!command::is_known(command::RESYNC));
}

// ---------------------------------------------------------------------------
// Layer 3: audit against the TypeScript control plane
// ---------------------------------------------------------------------------

#[test]
fn rust_and_typescript_agree_on_the_command_surface() {
    let ts = ts_protocol();
    // The zod registry keys: lines of the form `  "name.sub": z.object(...`
    let mut ts_commands = BTreeSet::new();
    for line in ts.lines() {
        let trimmed = line.trim_start();
        if !trimmed.starts_with('"') {
            continue;
        }
        let Some(end) = trimmed[1..].find('"') else {
            continue;
        };
        let name = &trimmed[1..=end];
        if trimmed[end + 2..].trim_start().starts_with(':') && name.contains('.') {
            ts_commands.insert(name.to_string());
        }
    }
    let ours: BTreeSet<String> = command::ALL.iter().map(|c| c.to_string()).collect();
    assert_eq!(
        ours, ts_commands,
        "Rust and TypeScript command surfaces diverged"
    );
}

#[test]
fn rust_and_typescript_agree_on_the_error_registry() {
    let ts = ts_protocol();
    let start = ts
        .find("ErrorCodeSchema = z.enum([")
        .expect("error enum present");
    let end = ts[start..].find("]);").expect("enum terminates") + start;
    let mut ts_codes = BTreeSet::new();
    for chunk in ts[start..end].split('"') {
        if chunk.starts_with("E_") {
            ts_codes.insert(chunk.to_string());
        }
    }
    let ours: BTreeSet<String> = ErrorCode::ALL
        .iter()
        .map(|c| c.as_str().to_string())
        .collect();
    assert_eq!(
        ours, ts_codes,
        "Rust and TypeScript error registries diverged"
    );
}

#[test]
fn rust_and_typescript_agree_on_the_engine_telemetry_fields() {
    // The frame-kind audit below does not look inside the frames. Telemetry is
    // the frame most likely to grow a field on one side only (Prompt 04 adds
    // qualityProfile; 05 will add decodeSessions values, 09/10 the output
    // fields), so audit its key set directly.
    let sample = EngineTelemetry {
        master_clock_frame: 0,
        master_clock_state: Some(MasterClockState::Stopped),
        dropped_frames_total: 0,
        render_gpu_time_ms: 0.0,
        decode_sessions: 0,
        vram_used_mib: 0.0,
        texture_cache_used_mib: 0.0,
        // The v0.4.6 NO-SESSION sentinel, sampled as a value (-1.0), not 0.0.
        stream_buffer_ms: nbe_protocol::STREAM_BUFFER_NO_SESSION_MS,
        // Optional: sampled with a value, per the rule below (v0.4.42 row 3).
        stream_base_frame: Some(9000),
        stream_delay_ms: Some(7000),
        stream_dumps: Some(1),
        stream_drain_left_ms: Some(4000),
        stream_places: stream_places(),
        record_space_mib: 0.0,
        master_clock_drift_ms: 0.0,
        fallback_active: false,
        fallback_by: vec!["held".into()],
        degradation_rung: 0,
        // SPEC §10.3 (v0.4.7): sampled with values, per the rule below.
        watchdog_trips_total: 3,
        watchdog_clears_total: 2,
        read_ahead_misses_total: 5,
        decode_failures_total: 2,
        unattributable_decode_failures_total: 1,
        quality_profile: Some(QualityProfile::Consumer),
        audio_underruns_total: 0,
        audio_drift_ms: 0.0,
        bus_peak_dbfs: Default::default(),
        // **The rule this fixture teaches — still live, and still the reason
        // every optional field below is sampled with a VALUE.** Superseded text
        // kept per §2c, because the lesson outlived the shape that taught it:
        //
        // > These fields are `skip_serializing_if = "Option::is_none"`, so a
        // > `None` sample serializes them to NOTHING — the key-set check below
        // > then never sees them, and the agreement holds vacuously while
        // > TypeScript knows nothing about the fields. That is exactly what
        // > happened when they were added: the suite read 16/16 while the TS
        // > schema, which is `.strict()`, would have REJECTED the whole frame
        // > the first time a real tick carried a value. Fourth instance of the
        // > shape the gate split was built to retire — a floor green about what
        // > it cannot see (§2a rule 7's neighbourhood).
        //
        // ZERO-COPY Phase 3b removed the `Option` from these two specific
        // fields (§10.1.1: always emitted, stubbed `"none"`), so they can no
        // longer serialize to nothing and no longer depend on the fixture's
        // care. The rule stands for every field that IS still optional here —
        // `quality_profile` today, and whatever is added next.
        record_tap_path: "zeroCopy".into(),
        record_tap_reason: "Table".into(),
        // SPEC v0.4.6. Sampled with a VALUE, not the `"none"` stub, per the
        // rule above: `"reconnecting"` is the token the field exists to carry
        // (a redial `streamState` does not show).
        stream_transport_state: "reconnecting".into(),
        // The take's line, sampled with a VALUE per the rule above: a failed
        // take carries its reason, which a `"none"` stub would leave null.
        record_take: nbe_protocol::RecordTakeLine::failed("disk full"),
        // The device-audio design record's device line and D5's ceiling,
        // sampled with values per the rule above: a lost device carries its
        // name and reason, and a show's ceiling its source.
        audio_device: nbe_protocol::AudioDeviceLine::lost("USB Interface", "unplugged"),
        audio_limiter_ceiling: nbe_protocol::LimiterCeilingLine {
            dbtp: -1.0,
            source: "show".into(),
        },
        overlay_state: nbe_protocol::OverlayStateLine::default(),
        live_inputs: Vec::new(),
        browsers: Vec::new(),
        // GUI PR 4: a second voice, sampled with values.
        soundboard_voices: vec![nbe_protocol::SoundboardVoiceLine {
            playback_id: 5,
            asset_id: "whoosh".into(),
            elapsed_ms: 200,
            duration_ms: 1000,
        }],
        engine_cpu_percent: nbe_protocol::NO_MEASUREMENT,
        frame_work_ms_max: nbe_protocol::NO_MEASUREMENT,
        frame_work_ms_mean: nbe_protocol::NO_MEASUREMENT,
        gpu: Some(nbe_protocol::GpuLine::none("discrete", "default")),
        program_momentary_lufs: nbe_protocol::NO_MEASUREMENT,
        program_short_term_lufs: nbe_protocol::NO_MEASUREMENT,
        program_integrated_lufs: nbe_protocol::NO_MEASUREMENT,
        program_true_peak_dbtp: nbe_protocol::NO_MEASUREMENT,
        audio_compressor: nbe_protocol::CompressorLine::none(),
        master_compressor_gr_db: 0.0,
        master_spectrum_db: None,
        audio_auto_level: nbe_protocol::AutoLevelLine::none(),
        audio_under_voice: nbe_protocol::UnderVoiceLine::default(),
        alert_counts_reading: false,
        autolevel_may_act: false,
        // Some, so the key is in the audited set (None is not emitted).
        view_item_has_audio: Some(false),
        mic_closed: Some(true),
    };
    let value = serde_json::to_value(&sample).expect("serializes");
    let ours: BTreeSet<String> = value.as_object().expect("object").keys().cloned().collect();

    let ts = ts_protocol();
    let start = ts
        .find("EngineTelemetryFrameSchema")
        .expect("engine telemetry schema present");
    // Comments are stripped BEFORE the terminator is located. Without this the
    // block ends at the first `.strict()` *mentioned in a comment*, and every
    // field below that comment drops out of the audited region.
    //
    // What that costs is a SPURIOUS RED, not a silent pass. The audit below
    // iterates the RUST keys and requires each to appear in the TypeScript
    // text, so a truncated block makes keys unfindable and the test fails
    // naming a field TypeScript actually has — sending whoever reads it to
    // hunt a schema mismatch that does not exist. Found here: a Phase 3b
    // comment explaining why the schema is strict shortened the block and the
    // audit failed on `audioDriftMs`, a field both sides had.
    //
    // Superseded wording kept per §2c — it had the failure mode backwards:
    //
    //   > silently truncating the audited region so every field below that
    //   > comment is checked vacuously — the same shape §2a rule 7 names,
    //   > arriving through a parser rather than a test. […] had the comment sat
    //   > one line lower it would have passed while auditing less.
    //
    // It cannot pass while auditing less. PR #26's two-key pass ran the case
    // analysis with the strip reverted: a decoy `.strict()` ABOVE a field
    // fails loudly; one BELOW every field passes, and correctly, because the
    // truncated block still contains every key the audit looks for. There is
    // no position that trades a real check for a green. The strip is still
    // worth having — it removes a trap that costs a debugging session — but
    // the trap is a false alarm, not a blind spot.
    let uncommented: String = ts[start..]
        .lines()
        .map(|l| match l.trim_start().starts_with("//") {
            true => "",
            false => l,
        })
        .collect::<Vec<_>>()
        .join("\n");
    let end = uncommented.find(".strict()").expect("schema terminates");
    let block = &uncommented[..end];
    for field in &ours {
        assert!(
            block.contains(&format!("{field}:")),
            "TypeScript engineTelemetry has no `{field}` field"
        );
    }
}

#[test]
fn quality_profile_matches_the_manifest_schema_enum() {
    // SPEC §10.5 and schemas/manifest.v0.4.json must agree on the spelling.
    let schema = std::fs::read_to_string(repo_root().join("schemas/manifest.v0.4.json"))
        .expect("schema is readable");
    let schema: serde_json::Value = serde_json::from_str(&schema).expect("schema parses");
    let declared: BTreeSet<String> = schema["properties"]["qualityProfile"]["enum"]
        .as_array()
        .expect("qualityProfile enum present")
        .iter()
        .map(|v| v.as_str().expect("string").to_string())
        .collect();
    let ours: BTreeSet<String> = QualityProfile::ALL
        .iter()
        .map(|p| p.as_str().to_string())
        .collect();
    assert_eq!(ours, declared);
}

#[test]
fn effective_quality_profile_never_exceeds_the_requested_one() {
    // SPEC §10.1.1: fast hardware does not promote a `consumer` show.
    assert_eq!(
        QualityProfile::Reference.capped_by(QualityProfile::Consumer),
        QualityProfile::Consumer
    );
    assert_eq!(
        QualityProfile::Potato.capped_by(QualityProfile::Reference),
        QualityProfile::Potato
    );
}

/// A fully populated `audioLevelCrossing` frame (B1).
fn audio_level_crossing(direction: CrossingDirection) -> EngineFrame {
    EngineFrame::AudioLevelCrossing {
        v: PROTOCOL_VERSION.into(),
        ts: 1_768_000_000_123.25,
        bus: "mic".into(),
        threshold_dbfs: -12.0,
        direction,
        level_dbfs: -3.5,
        master_frame: 54012,
    }
}

#[test]
fn crossing_direction_tokens_are_stable() {
    assert_eq!(
        serde_json::to_value(CrossingDirection::Rising).unwrap(),
        serde_json::json!("rising")
    );
    assert_eq!(
        serde_json::to_value(CrossingDirection::Falling).unwrap(),
        serde_json::json!("falling")
    );
}

/// The frame-kind audit below checks that TypeScript knows the KIND; this
/// checks it knows every FIELD, the telemetry audit's shape: the Rust frame's
/// serialized keys, each present in the TypeScript schema's block. `.strict()`
/// rejects a frame whole on an unknown key, so a field Rust sends and
/// TypeScript does not name would drop every crossing.
#[test]
fn rust_and_typescript_agree_on_the_audio_level_crossing_fields() {
    let value = serde_json::to_value(audio_level_crossing(CrossingDirection::Rising)).unwrap();
    let ours: BTreeSet<String> = value.as_object().unwrap().keys().cloned().collect();
    assert_eq!(
        ours,
        [
            "bus",
            "direction",
            "kind",
            "levelDbfs",
            "masterFrame",
            "thresholdDbfs",
            "ts",
            "v"
        ]
        .into_iter()
        .map(String::from)
        .collect::<BTreeSet<_>>(),
        "the Rust frame's wire keys"
    );
    let ts = ts_protocol();
    let start = ts
        .find("AudioLevelCrossingFrameSchema = z")
        .expect("TypeScript has an AudioLevelCrossingFrameSchema");
    let uncommented: String = ts[start..]
        .lines()
        .map(|l| match l.trim_start().starts_with("//") {
            true => "",
            false => l,
        })
        .collect::<Vec<_>>()
        .join("\n");
    let block = &uncommented[..uncommented.find(".strict()").expect("schema terminates")];
    for field in &ours {
        assert!(
            block.contains(&format!("{field}:")),
            "TypeScript audioLevelCrossing has no `{field}` field"
        );
    }
    assert!(
        block.contains("z.enum([\"rising\", \"falling\"])"),
        "TypeScript's direction enum must be exactly the Rust tokens"
    );
}

/// `directiveRefused` (2026-12-02): its wire, and every key named in the
/// TypeScript schema (`.strict()` would drop the frame whole on one it lacks).
#[test]
fn rust_and_typescript_agree_on_the_directive_refused_fields() {
    let frame = EngineFrame::DirectiveRefused {
        v: "0.3".into(),
        state_version: 7,
        command: "record.start".into(),
        code: "E_DISK".into(),
        reason: "only 900 MiB free".into(),
    };
    let value = serde_json::to_value(&frame).unwrap();
    assert_eq!(
        value,
        serde_json::json!({"v": "0.3", "kind": "directiveRefused", "stateVersion": 7, "command": "record.start", "code": "E_DISK", "reason": "only 900 MiB free"})
    );
    assert_eq!(
        serde_json::from_value::<EngineFrame>(value.clone()).unwrap(),
        frame
    );
    let ts = ts_protocol();
    let start = ts
        .find("DirectiveRefusedFrameSchema = z")
        .expect("TypeScript has a DirectiveRefusedFrameSchema");
    let block = &ts[start..start + ts[start..].find(".strict()").expect("schema terminates")];
    for field in value.as_object().unwrap().keys() {
        assert!(
            block.contains(&format!("{field}:")),
            "TypeScript directiveRefused has no `{field}` field"
        );
    }
}

/// `audioLevels` (v0.4.46 row 26): its wire, and every key named in the
/// TypeScript schema (`.strict()` would drop the frame whole on one it lacks).
#[test]
fn rust_and_typescript_agree_on_the_audio_levels_fields() {
    let frame = EngineFrame::AudioLevels {
        v: PROTOCOL_VERSION.into(),
        bus_peak_dbfs: [("mic".to_string(), -18.5), ("guest:g1".to_string(), -60.0)].into(),
        master_spectrum_db: Some(vec![-40.5; 2]),
    };
    let value = serde_json::to_value(&frame).unwrap();
    assert_eq!(
        value,
        serde_json::json!({"v": PROTOCOL_VERSION, "kind": "audioLevels", "busPeakDbfs": {"mic": -18.5, "guest:g1": -60.0}, "masterSpectrumDb": [-40.5, -40.5]})
    );
    let ts = ts_protocol();
    let start = ts
        .find("AudioLevelsFrameSchema = z")
        .expect("TypeScript has an AudioLevelsFrameSchema");
    let block = &ts[start..start + ts[start..].find(".strict()").expect("schema terminates")];
    for field in value.as_object().unwrap().keys() {
        assert!(
            block.contains(&format!("{field}:")),
            "TypeScript audioLevels has no `{field}` field"
        );
    }
}

/// `media` (v0.4.46 row 36): its wire, and every key named in the TypeScript
/// schema that reads it.
#[test]
fn rust_and_typescript_agree_on_the_media_fields() {
    let report = nbe_protocol::MediaReport {
        id: "media-storm".into(),
        state: nbe_protocol::MediaState::Ready,
        transform: Some(nbe_protocol::MediaBox {
            x: 0.25,
            y: 0.0,
            w: 0.5,
            h: 1.0,
        }),
        duration_frames: Some(74),
        has_audio: true,
        chart: Some(nbe_protocol::ChartFacts {
            title: "Two runs".into(),
            lines: vec![nbe_protocol::ChartLine {
                id: "people".into(),
                name: "World population".into(),
            }],
            cases: vec!["Business as usual".into()],
        }),
        reason: Some("words".into()),
    };
    let bare = nbe_protocol::MediaReport {
        state: nbe_protocol::MediaState::Loading,
        transform: None,
        duration_frames: None,
        has_audio: false,
        chart: None,
        reason: None,
        ..report.clone()
    };
    let value = serde_json::to_value(EngineFrame::Media {
        v: PROTOCOL_VERSION.into(),
        media: vec![report, bare],
    })
    .unwrap();
    assert_eq!(
        value,
        serde_json::json!({"v": PROTOCOL_VERSION, "kind": "media", "media": [
            {"id": "media-storm", "state": "ready", "transform": {"x": 0.25, "y": 0.0, "w": 0.5, "h": 1.0},
             "durationFrames": 74, "hasAudio": true, "reason": "words",
             "chart": {"title": "Two runs", "lines": [{"id": "people", "name": "World population"}], "cases": ["Business as usual"]}},
            {"id": "media-storm", "state": "loading", "hasAudio": false},
        ]})
    );
    let ts = ts_protocol();
    let start = ts
        .find("MediaReportFrameSchema = z")
        .expect("TypeScript has a MediaReportFrameSchema");
    let block = &ts[start
        ..start
            + ts[start..]
                .find("\n  .strict()")
                .expect("schema terminates")];
    for field in value["media"][0].as_object().unwrap().keys() {
        assert!(
            block.contains(&format!("{field}:")) || block.contains(&format!("{field},")),
            "TypeScript media has no `{field}` field"
        );
    }
}

/// v0.4.46 row 62: the `slides` frame as it travels, and the TypeScript schema
/// that reads it.
#[test]
fn rust_and_typescript_agree_on_the_slides_fields() {
    let at = |on: &str, scene: Option<&str>, picture: Option<&str>| nbe_protocol::SlidesReport {
        on: on.into(),
        scene_id: scene.map(str::to_string),
        element_id: "trip".into(),
        asset_id: picture.map(str::to_string),
    };
    let value = serde_json::to_value(EngineFrame::Slides {
        v: PROTOCOL_VERSION.into(),
        slides: vec![
            at("view", Some("S1"), Some("beach")),
            at("preview", None, None),
        ],
    })
    .unwrap();
    assert_eq!(
        value,
        serde_json::json!({"v": PROTOCOL_VERSION, "kind": "slides", "slides": [
            {"on": "view", "sceneId": "S1", "elementId": "trip", "assetId": "beach"},
            {"on": "preview", "elementId": "trip"},
        ]})
    );
    let ts = ts_protocol();
    let start = ts
        .find("SlidesFrameSchema = z")
        .expect("TypeScript has a SlidesFrameSchema");
    let block = &ts[start
        ..start
            + ts[start..]
                .find("\n  .strict()")
                .expect("schema terminates")];
    for field in value["slides"][0].as_object().unwrap().keys() {
        assert!(
            block.contains(&format!("{field}:")),
            "TypeScript slides has no `{field}` field"
        );
    }
}

/// v0.4.46 row 84: the `clips` frame as it travels, and the TypeScript schema
/// that reads it.
#[test]
fn rust_and_typescript_agree_on_the_clips_fields() {
    let since = |scene: Option<&str>| nbe_protocol::ClipReport {
        scene_id: scene.map(str::to_string),
        element_id: "report".into(),
        since_frame: 900,
        frames: 150,
    };
    let value = serde_json::to_value(EngineFrame::Clips {
        v: PROTOCOL_VERSION.into(),
        clips: vec![since(Some("S1")), since(None)],
    })
    .unwrap();
    assert_eq!(
        value,
        serde_json::json!({"v": PROTOCOL_VERSION, "kind": "clips", "clips": [
            {"sceneId": "S1", "elementId": "report", "sinceFrame": 900, "frames": 150},
            {"elementId": "report", "sinceFrame": 900, "frames": 150},
        ]})
    );
    let ts = ts_protocol();
    let start = ts
        .find("ClipsFrameSchema = z")
        .expect("TypeScript has a ClipsFrameSchema");
    let end = ts[start..].find("\n  .strict()").expect("it terminates");
    let block = &ts[start..start + end];
    for field in value["clips"][0].as_object().unwrap().keys() {
        assert!(
            block.contains(&format!("{field}:")),
            "TypeScript clips has no `{field}` field"
        );
    }
}

/// v0.4.46 row 85: the `heard` frame as it travels, and the TypeScript schema
/// that reads it.
#[test]
fn rust_and_typescript_agree_on_the_heard_fields() {
    let value = serde_json::to_value(EngineFrame::Heard {
        v: PROTOCOL_VERSION.into(),
        hears: "on".into(),
        words: vec![nbe_protocol::HeardWord {
            word: "Good".into(),
            frame: 900,
            frames: 9,
        }],
        pause: true,
    })
    .unwrap();
    assert_eq!(
        value,
        serde_json::json!({"v": PROTOCOL_VERSION, "kind": "heard", "hears": "on", "pause": true,
            "words": [{"word": "Good", "frame": 900, "frames": 9}]})
    );
    let ts = ts_protocol();
    let start = ts
        .find("HeardFrameSchema = z")
        .expect("TypeScript has a HeardFrameSchema");
    let end = ts[start..].find("\n  .strict()").expect("it terminates");
    let block = &ts[start..start + end];
    let (frame, word) = (value.as_object().unwrap(), value["words"][0].as_object());
    for field in frame.keys().chain(word.unwrap().keys()) {
        assert!(
            block.contains(&format!("{field}:")),
            "TypeScript heard has no `{field}` field"
        );
    }
    for state in ["off", "missing", "starting", "on", "stopped"] {
        assert!(block.contains(&format!("\"{state}\"")), "nor `{state}`");
    }
}

/// v0.4.46 row 39: the `devices` frame as it travels, and the TypeScript
/// schema that reads it.
#[test]
fn rust_and_typescript_agree_on_the_device_fields() {
    let device = |id: &str, name: &str| nbe_protocol::InputDevice {
        id: id.into(),
        name: name.into(),
    };
    let value = serde_json::to_value(EngineFrame::Devices {
        v: PROTOCOL_VERSION.into(),
        cameras: vec![device("cam", "A camera")],
        microphones: vec![device("mic", "A microphone")],
        inputs: vec![
            nbe_protocol::InputReport {
                input: "camera:main".into(),
                device: Some("cam".into()),
                name: Some("A camera".into()),
                state: nbe_protocol::InputState::Failed,
                runs: true,
                reason: Some("words".into()),
            },
            nbe_protocol::InputReport {
                input: "mic".into(),
                device: None,
                name: None,
                state: nbe_protocol::InputState::Off,
                runs: false,
                reason: None,
            },
        ],
        webcam: nbe_protocol::WebcamReport {
            state: nbe_protocol::WebcamState::Failed,
            reason: Some("words".into()),
        },
    })
    .unwrap();
    assert_eq!(
        value,
        serde_json::json!({"v": PROTOCOL_VERSION, "kind": "devices",
        "cameras": [{"id": "cam", "name": "A camera"}],
        "microphones": [{"id": "mic", "name": "A microphone"}],
        "inputs": [
            {"input": "camera:main", "device": "cam", "name": "A camera", "state": "failed", "runs": true, "reason": "words"},
            {"input": "mic", "state": "off", "runs": false},
        ],
        "webcam": {"state": "failed", "reason": "words"}})
    );
    let ts = ts_protocol();
    let start = ts
        .find("DevicesFrameSchema = z")
        .expect("TypeScript has a DevicesFrameSchema");
    let block = &ts[start
        ..start
            + ts[start..]
                .find("\n  .strict()")
                .expect("schema terminates")];
    for field in value["inputs"][0].as_object().unwrap().keys() {
        assert!(
            block.contains(&format!("{field}:")),
            "TypeScript devices has no `{field}` field"
        );
    }
    let states = block
        .split_once("z.enum([")
        .and_then(|(_, rest)| rest.split_once(']'))
        .expect("the states")
        .0;
    use nbe_protocol::InputState as S;
    let ours: Vec<String> = [S::Opening, S::On, S::Unplugged, S::Failed, S::Off]
        .iter()
        .map(|s| serde_json::to_string(s).unwrap())
        .collect();
    assert_eq!(states, ours.join(", "));
    let states = block
        .split_once("webcam: z.object({ state: z.enum([")
        .and_then(|(_, rest)| rest.split_once(']'))
        .expect("the camera's states")
        .0;
    use nbe_protocol::WebcamState as W;
    let ours: Vec<String> = [W::Off, W::Opening, W::On, W::Missing, W::Failed]
        .iter()
        .map(|s| serde_json::to_string(s).unwrap())
        .collect();
    assert_eq!(states, ours.join(", "));
}

#[test]
fn rust_and_typescript_agree_on_the_engine_frame_kinds() {
    let ts = ts_protocol();
    for kind in EngineFrame::KINDS {
        assert!(
            ts.contains(&format!("z.literal(\"{kind}\")")),
            "TypeScript has no `{kind}` engine frame"
        );
    }
    // And nothing extra on the TypeScript side.
    let ts_kinds: BTreeSet<&str> = [
        "engineTelemetry",
        "appliedStateVersion",
        "itemEvent",
        "resyncRequest",
        "audioLevelCrossing",
        "engineHello",
        "directiveRefused",
        "audioLevels",
        "media",
        "devices",
    ]
    .into_iter()
    .filter(|k| ts.contains(&format!("z.literal(\"{k}\")")))
    .collect();
    let ours: BTreeSet<&str> = EngineFrame::KINDS.iter().copied().collect();
    assert_eq!(ours, ts_kinds);
}

/// Every numbered list in the normative spec numbers consistently.
///
/// §19.3's "the preflight test suite MUST include" list acquired a second item
/// 12 and a second item 13 when two rows were inserted without renumbering the
/// four behind them: eighteen entries numbered to sixteen. Nothing consumes
/// those numbers programmatically, so nothing broke — but the document cites
/// its own checklist rows by number elsewhere (`§12.11.3 #1`, `§7.15 #2`), and
/// two reviewers read past it.
///
/// This lives here rather than in CI because the spec is already this file's
/// fixture, and a check that only runs on a runner is a check nobody runs
/// before pushing. It is scoped to the spec documents on purpose: review
/// reports quote defects like this one verbatim as evidence, and a lint that
/// flagged the evidence would be a lint people learn to ignore.
#[test]
fn the_specs_numbered_lists_number_consistently() {
    let mut problems = Vec::new();
    for entry in std::fs::read_dir(repo_root().join("docs")).expect("docs is readable") {
        let path = entry.expect("readable entry").path();
        let name = path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .to_string();
        if !(name.starts_with("spec.v") && name.ends_with(".md")) {
            continue;
        }
        let text = std::fs::read_to_string(&path).expect("spec is readable");
        // A run is consecutive lines opening with `N. `; anything else ends it.
        let mut run: Vec<(usize, u32)> = Vec::new();
        let check = |run: &[(usize, u32)], problems: &mut Vec<String>| {
            if run.len() < 3 {
                return;
            }
            let mut seen: BTreeSet<u32> = BTreeSet::new();
            for (line, n) in run {
                if !seen.insert(*n) {
                    problems.push(format!(
                        "{name}:{line}: item {n} repeats inside the list starting at line {}",
                        run[0].0
                    ));
                }
            }
        };
        for (i, line) in text.lines().enumerate() {
            let numbered = line
                .split_once(". ")
                .and_then(|(head, _)| head.parse::<u32>().ok());
            match numbered {
                Some(n) => run.push((i + 1, n)),
                None => {
                    if !line.trim().is_empty() {
                        check(&run, &mut problems);
                        run.clear();
                    }
                }
            }
        }
        check(&run, &mut problems);
    }
    assert!(
        problems.is_empty(),
        "numbered lists must not repeat an item number:\n  {}",
        problems.join("\n  ")
    );
}

// ---------------------------------------------------------------------------
// SPEC v0.4.8 row 2: the take payload's two durations
// ---------------------------------------------------------------------------

fn take_payload_fixture() -> serde_json::Value {
    let path = repo_root().join("crates/nbe-protocol/tests/fixtures/take_payloads.json");
    serde_json::from_str(&std::fs::read_to_string(path).expect("the fixture is readable"))
        .expect("the fixture is JSON")
}

/// Every JSON number as an f64, recursively, so `10` and `10.0` compare equal.
fn numeric(v: &serde_json::Value) -> serde_json::Value {
    match v {
        serde_json::Value::Number(n) => serde_json::json!(n.as_f64()),
        serde_json::Value::Array(a) => a.iter().map(numeric).collect(),
        serde_json::Value::Object(o) => o.iter().map(|(k, v)| (k.clone(), numeric(v))).collect(),
        other => other.clone(),
    }
}

/// The shared fixture, Rust's half (the control plane's half is in
/// `protocol.test.ts`): every valid payload reads as `TakePayload` and
/// round-trips byte-for-key, and every invalid one is refused, as the engine
/// refuses it.
#[test]
fn take_payload_fixture_reads_round_trips_and_refuses() {
    let fixture = take_payload_fixture();
    let valid = fixture["valid"].as_array().expect("valid cases");
    let invalid = fixture["invalid"].as_array().expect("invalid cases");
    assert!(
        valid.len() >= 5 && invalid.len() >= 3,
        "the fixture is not empty"
    );
    for case in valid {
        let wire = &case["payload"];
        let p: TakePayload = serde_json::from_value(wire.clone())
            .unwrap_or_else(|e| panic!("{}: does not read: {e}", case["name"]));
        round_trip(&p);
        // Numbers compare as numbers: the control plane writes `rampMs: 10`
        // (a JavaScript number), Rust's f64 writes `10.0`, and both are 10.
        assert_eq!(
            numeric(&serde_json::to_value(&p).unwrap()),
            numeric(wire),
            "{}: what Rust writes back is what the control plane sent",
            case["name"]
        );
    }
    for case in invalid {
        assert!(
            serde_json::from_value::<TakePayload>(case["payload"].clone()).is_err(),
            "{}: must be refused",
            case["name"]
        );
    }
}

/// Rust's wire keys, each present in the TypeScript schema's block: the
/// payload's eight (`direction`, v0.4.43 row 1; `stingAssetId` and
/// `cutPointFrame`, row 2), and the audio object's three. The two durations are
/// distinct keys on the wire, and that is the row's point.
#[test]
fn rust_and_typescript_agree_on_the_take_payload_fields() {
    let full = TakePayload {
        transition: Some("mix".into()),
        transition_duration_frames: Some(15),
        direction: Some("right".into()),
        sting_asset_id: Some("STING".into()),
        cut_point_frame: Some(12),
        item_duration_frames: Some(150),
        audio: Some(TakeAudio {
            transition: Some("follow".into()),
            duration_frames: Some(15),
            ramp_ms: Some(10.0),
        }),
        visible_overlays: Some(vec!["lower_third".into()]),
        hand_position: Some(0.25),
        easing: Some("easeIn".into()),
        color: Some("#000000".into()),
        shape: Some("circle".into()),
        softness: Some(0.1),
        matte_asset_id: Some("RAMP".into()),
        then_preview: Some("B1".into()),
    };
    let value = serde_json::to_value(&full).unwrap();
    let ours: BTreeSet<String> = value.as_object().unwrap().keys().cloned().collect();
    assert_eq!(
        ours,
        [
            "audio",
            "color",
            "cutPointFrame",
            "direction",
            "durationFrames",
            "easing",
            "handPosition",
            "itemDurationFrames",
            "matteAssetId",
            "shape",
            "softness",
            "stingAssetId",
            "thenPreview",
            "transition",
            "visibleOverlays"
        ]
        .into_iter()
        .map(String::from)
        .collect::<BTreeSet<_>>(),
        "the Rust payload's wire keys"
    );
    let audio: BTreeSet<String> = value["audio"]
        .as_object()
        .unwrap()
        .keys()
        .cloned()
        .collect();
    let ts = ts_protocol();
    let start = ts
        .find("TakeDirectivePayloadSchema = z")
        .expect("TypeScript has a TakeDirectivePayloadSchema");
    let uncommented: String = ts[start..]
        .lines()
        .map(|l| match l.trim_start().starts_with("//") {
            true => "",
            false => l,
        })
        .collect::<Vec<_>>()
        .join("\n");
    // The payload's block ends at its own `.strict();` (the audio object's
    // `.strict()` is followed by `.optional()`).
    let block = &uncommented[..uncommented.find(".strict();").expect("schema terminates")];
    for field in ours.iter().chain(audio.iter()) {
        assert!(
            block.contains(&format!("{field}:")),
            "TypeScript's take payload has no `{field}` field"
        );
    }
}

// ---------------------------------------------------------------------------
// SPEC v0.4.8 row 3: show.resync's `viewItemEnd`
// ---------------------------------------------------------------------------

fn resync_end_fixture() -> serde_json::Value {
    let path = repo_root().join("crates/nbe-protocol/tests/fixtures/resync_view_item_end.json");
    serde_json::from_str(&std::fs::read_to_string(path).expect("the fixture is readable"))
        .expect("the fixture is JSON")
}

/// The shared fixture, Rust's half (the control plane's half is in
/// `protocol.test.ts`): every valid end reads as `ResyncViewItemEnd` and
/// round-trips exactly, the clamped zero included, and every invalid one is
/// refused, as the engine refuses the resync that carries it.
#[test]
fn resync_view_item_end_fixture_reads_round_trips_and_refuses() {
    let fixture = resync_end_fixture();
    let valid = fixture["valid"].as_array().expect("valid cases");
    let invalid = fixture["invalid"].as_array().expect("invalid cases");
    assert!(
        valid.len() >= 2 && invalid.len() >= 6,
        "the fixture is not empty"
    );
    assert!(
        valid.iter().any(|c| c["end"]["remainingFrames"] == 0),
        "the clamped zero is among the valid cases"
    );
    for case in valid {
        let wire = &case["end"];
        let end: ResyncViewItemEnd = serde_json::from_value(wire.clone())
            .unwrap_or_else(|e| panic!("{}: does not read: {e}", case["name"]));
        round_trip(&end);
        assert_eq!(
            &serde_json::to_value(&end).unwrap(),
            wire,
            "{}: what Rust writes back is what the control plane sent",
            case["name"]
        );
    }
    for case in invalid {
        assert!(
            serde_json::from_value::<ResyncViewItemEnd>(case["end"].clone()).is_err(),
            "{}: must be refused",
            case["name"]
        );
    }
}

/// Rust's wire keys and `ResyncViewItemEndSchema`'s, in both directions: the
/// object is small enough to pin exactly.
#[test]
fn rust_and_typescript_agree_on_the_resync_view_item_end_fields() {
    let value = serde_json::to_value(ResyncViewItemEnd {
        item_ref: "A1".into(),
        remaining_frames: 0,
    })
    .unwrap();
    let ours: BTreeSet<String> = value.as_object().unwrap().keys().cloned().collect();
    assert_eq!(
        ours,
        ["itemRef", "remainingFrames"]
            .into_iter()
            .map(String::from)
            .collect::<BTreeSet<_>>(),
        "the Rust end's wire keys"
    );
    let ts = ts_protocol();
    let start = ts
        .find("ResyncViewItemEndSchema = z")
        .expect("TypeScript has a ResyncViewItemEndSchema");
    let rest = &ts[start..];
    let block = &rest[..rest.find(".strict();").expect("the schema is strict")];
    let theirs: BTreeSet<String> = block
        .lines()
        .filter(|l| !l.trim_start().starts_with("//"))
        .filter_map(|l| {
            let t = l.trim_start();
            let key = t.split(':').next()?;
            (t.contains(':') && key.chars().all(|c| c.is_ascii_alphanumeric()))
                .then(|| key.to_string())
        })
        .collect();
    assert_eq!(
        ours, theirs,
        "Rust's and TypeScript's resync end have the same keys"
    );
}

// ---------------------------------------------------------------------------
// SPEC v0.4.8 row 5: show.resync's package identity
// ---------------------------------------------------------------------------

fn resync_package_fixture() -> serde_json::Value {
    let path = repo_root().join("crates/nbe-protocol/tests/fixtures/resync_package.json");
    serde_json::from_str(&std::fs::read_to_string(path).expect("the fixture is readable"))
        .expect("the fixture is JSON")
}

/// The shared fixture, Rust's half (the control plane's half is in
/// `protocol.test.ts`): every valid pair reads through `ResyncPackage::read`
/// and round-trips exactly, and every invalid one is refused, as the engine
/// refuses the resync that carries it.
#[test]
fn resync_package_fixture_reads_round_trips_and_refuses() {
    let fixture = resync_package_fixture();
    let valid = fixture["valid"].as_array().expect("valid cases");
    let invalid = fixture["invalid"].as_array().expect("invalid cases");
    assert!(
        valid.len() >= 4 && invalid.len() >= 6,
        "the fixture is not empty"
    );
    for case in valid {
        let wire = &case["pair"];
        let pair = ResyncPackage::read(wire.clone())
            .unwrap_or_else(|e| panic!("{}: does not read: {e}", case["name"]));
        round_trip(&pair);
        assert_eq!(
            &serde_json::to_value(&pair).unwrap(),
            wire,
            "{}: what Rust writes back is what the control plane sent",
            case["name"]
        );
    }
    for case in invalid {
        assert!(
            ResyncPackage::read(case["pair"].clone()).is_err(),
            "{}: must be refused",
            case["name"]
        );
    }
}

/// Rust's wire keys and `ResyncPackageSchema`'s, in both directions.
#[test]
fn rust_and_typescript_agree_on_the_resync_package_fields() {
    let value = serde_json::to_value(ResyncPackage {
        package_path: Some("/p".into()),
        package_load_state_version: Some(1),
    })
    .unwrap();
    let ours: BTreeSet<String> = value.as_object().unwrap().keys().cloned().collect();
    assert_eq!(
        ours,
        ["packageLoadStateVersion", "packagePath"]
            .into_iter()
            .map(String::from)
            .collect::<BTreeSet<_>>(),
        "the Rust pair's wire keys"
    );
    let ts = ts_protocol();
    let start = ts
        .find("ResyncPackageSchema = z")
        .expect("TypeScript has a ResyncPackageSchema");
    let rest = &ts[start..];
    let block = &rest[..rest.find(".strict()").expect("the schema is strict")];
    let theirs: BTreeSet<String> = block
        .lines()
        .filter(|l| !l.trim_start().starts_with("//"))
        .filter_map(|l| {
            let t = l.trim_start();
            let key = t.split(':').next()?;
            (t.contains(':') && key.chars().all(|c| c.is_ascii_alphanumeric()))
                .then(|| key.to_string())
        })
        .collect();
    assert_eq!(
        ours, theirs,
        "Rust's and TypeScript's pair have the same keys"
    );
}

/// Review4 step 8 (#126): the engine writes, and the control plane reads, one
/// prefix for a held decode failure. Both sides name it as a constant, and
/// they are the same string.
#[test]
fn rust_and_typescript_agree_on_the_held_detail_prefix() {
    assert_eq!(HELD_DETAIL_PREFIX, "held:");
    let ts = ts_protocol();
    assert!(
        ts.contains(&format!(
            "export const HELD_DETAIL_PREFIX = \"{HELD_DETAIL_PREFIX}\";"
        )),
        "TypeScript's HELD_DETAIL_PREFIX must be exactly {HELD_DETAIL_PREFIX:?}"
    );
}

/// `show.getState`'s rundown item (the user's ruling of 2026-11-18 07:25,
/// item 3): `ShowStateItem`'s wire keys and the keys of the item literal
/// `showStateView` builds in `state.ts`, in both directions.
#[test]
fn rust_and_typescript_agree_on_the_show_state_item_fields() {
    let value = serde_json::to_value(ShowStateItem {
        media: None,
        id: "A1".into(),
        kind: "clip".into(),
        duration_frames: None,
        planned_frames: None,
        auto_follow: false,
        state: "READY".into(),
        held_failure: None,
        scene_ref: None,
        clip: false,
        transition_in: None,
        transition_from: None,
        skipped: false,
        added: false,
        graphics: vec![],
    })
    .unwrap();
    let ours: BTreeSet<String> = value.as_object().unwrap().keys().cloned().collect();
    let state_ts = std::fs::read_to_string(repo_root().join("packages/control-plane/src/state.ts"))
        .expect("state.ts is readable");
    let start = state_ts
        .find("items: [...pkg.items.values()].map((i) => ({")
        .expect("showStateView builds the rundown's items");
    let rest = &state_ts[start..];
    let rest = &rest[rest.find('\n').unwrap() + 1..];
    let block = &rest[..rest.find("}))").expect("the item literal ends")];
    let theirs: BTreeSet<String> = block
        .lines()
        .filter(|l| !l.trim_start().starts_with("//"))
        .filter_map(|l| {
            let t = l.trim_start();
            let key = t.split(':').next()?;
            (t.contains(':') && key.chars().all(|c| c.is_ascii_alphanumeric()))
                .then(|| key.to_string())
        })
        .collect();
    assert_eq!(
        ours, theirs,
        "Rust's ShowStateItem and state.ts's rundown item have the same keys"
    );
    assert!(
        ours.contains("heldFailure"),
        "the held failure is on the wire"
    );
}

/// A fully populated `engineHello` (review4 step 7a).
fn hello_fields() -> Box<EngineHello> {
    Box::new(EngineHello {
        engine_instance_id: "18a2b3c4d5e6f708-4d2".into(),
        started_at_ms: 1_768_000_000_123.5,
        show_running: true,
        master_frame: Some(54_012),
        last_applied_state_version: 413,
        package: Some(HelloPackage {
            path: "/shows/evening".into(),
            load_state_version: 12,
        }),
        view_item: Some("A1".into()),
        view_item_start_frame: Some(53_900),
        preview_item: Some("A2".into()),
        visible_overlays: vec!["lower_third".into(), "ticker".into()],
        fallback_active: false,
        recording: true,
        stream_transport_state: "publishing".into(),
    })
}

fn engine_hello() -> EngineFrame {
    EngineFrame::EngineHello {
        v: PROTOCOL_VERSION.into(),
        fields: hello_fields(),
    }
}

/// One TypeScript schema block, comments dropped, up to its `.strict()`.
fn ts_block(ts: &str, marker: &str) -> String {
    let start = ts
        .find(marker)
        .unwrap_or_else(|| panic!("TypeScript has {marker}"));
    let uncommented: String = ts[start..]
        .lines()
        .map(|l| match l.trim_start().starts_with("//") {
            true => "",
            false => l,
        })
        .collect::<Vec<_>>()
        .join("\n");
    uncommented[..uncommented.find(".strict()").expect("schema terminates")].to_string()
}

/// Review4 step 7a: every key Rust sends in `engineHello`, and in its package,
/// is named in the TypeScript schema (`.strict()` would drop the frame whole).
/// A null is sent as `null`, never omitted.
#[test]
fn rust_and_typescript_agree_on_the_engine_hello_fields() {
    let ts = ts_protocol();
    let empty = serde_json::to_value(EngineFrame::EngineHello {
        v: PROTOCOL_VERSION.into(),
        fields: Box::new(EngineHello {
            master_frame: None,
            package: None,
            view_item: None,
            view_item_start_frame: None,
            preview_item: None,
            ..*hello_fields()
        }),
    })
    .unwrap();
    for key in [
        "masterFrame",
        "package",
        "viewItem",
        "viewItemStartFrame",
        "previewItem",
    ] {
        assert_eq!(
            empty.get(key),
            Some(&serde_json::Value::Null),
            "`{key}` is sent as null"
        );
    }
    let value = serde_json::to_value(engine_hello()).unwrap();
    let ours: BTreeSet<String> = value.as_object().unwrap().keys().cloned().collect();
    assert_eq!(
        ours,
        [
            "engineInstanceId",
            "fallbackActive",
            "kind",
            "lastAppliedStateVersion",
            "masterFrame",
            "package",
            "previewItem",
            "recording",
            "showRunning",
            "startedAtMs",
            "streamTransportState",
            "v",
            "viewItem",
            "viewItemStartFrame",
            "visibleOverlays",
        ]
        .into_iter()
        .map(String::from)
        .collect::<BTreeSet<_>>(),
        "the Rust frame's wire keys"
    );
    let block = ts_block(&ts, "EngineHelloFrameSchema = z");
    for field in &ours {
        assert!(
            block.contains(&format!("{field}:")),
            "TypeScript engineHello has no `{field}` field"
        );
    }
    let pkg: BTreeSet<String> = value["package"]
        .as_object()
        .unwrap()
        .keys()
        .cloned()
        .collect();
    let block = ts_block(&ts, "EngineHelloPackageSchema = z");
    for field in &pkg {
        assert!(
            block.contains(&format!("{field}:")),
            "TypeScript engineHello.package has no `{field}` field"
        );
    }
    assert_eq!(pkg.len(), 2, "path and loadStateVersion");
}

/// The fields a Rust struct DECLARES (its `pub name:` lines in the protocol
/// source), camelCased as serde writes them. Read from the source, not from a
/// serialized sample: a sample omits every `Option` field set to `None` under
/// `skip_serializing_if`, which is how `masterSpectrumDb` (v0.4.35) slipped
/// past the sample-based audit above and the control plane's strict schema
/// would have refused every frame with the analyzer on.
fn declared_fields(rust_struct: &str) -> Vec<String> {
    let src = std::fs::read_to_string(repo_root().join("crates/nbe-protocol/src/lib.rs"))
        .expect("protocol source");
    let head = format!("pub struct {rust_struct} {{");
    let start = src
        .find(&head)
        .unwrap_or_else(|| panic!("no struct {rust_struct}"));
    let body = &src[start + head.len()..];
    let body = &body[..body.find("\n}").expect("struct closes")];
    body.lines()
        .filter_map(|l| l.strip_prefix("    pub "))
        .map(|l| {
            let name = &l[..l.find(':').expect("a field")];
            let mut out = String::new();
            let mut up = false;
            for c in name.chars() {
                if c == '_' {
                    up = true;
                } else if up {
                    out.extend(c.to_uppercase());
                    up = false;
                } else {
                    out.push(c);
                }
            }
            out
        })
        .collect()
}

/// A TypeScript schema's text, `export const <name> =` to its `.strict()`,
/// comments stripped first (the audit above explains why).
fn ts_schema_block(name: &str) -> String {
    let ts = ts_protocol();
    let start = ts
        .find(&format!("export const {name} ="))
        .unwrap_or_else(|| panic!("no TypeScript {name}"));
    let uncommented: String = ts[start..]
        .lines()
        .map(|l| {
            if l.trim_start().starts_with("//") {
                ""
            } else {
                l
            }
        })
        .collect::<Vec<_>>()
        .join("\n");
    let end = uncommented.find(".strict()").expect("schema terminates");
    uncommented[..end].to_string()
}

/// The operator's order of 2026-12-07: every field the engine tick can emit,
/// at the top level and inside each line the control plane parses strictly,
/// is a key of the control plane's schema, so a new tick field cannot reach
/// a control plane that refuses it. Fails naming the field and the schema.
#[test]
fn every_declared_tick_field_is_in_the_control_planes_strict_schema() {
    let pairs = [
        ("EngineTelemetry", "EngineTelemetryFrameSchema"),
        ("RecordTakeLine", "RecordTakeLineSchema"),
        ("SoundboardVoiceLine", "SoundboardVoiceLineSchema"),
        ("AudioDeviceLine", "AudioDeviceLineSchema"),
        ("AutoLevelLine", "AutoLevelLineSchema"),
        ("UnderVoiceLine", "UnderVoiceLineSchema"),
        ("CompressorLine", "CompressorLineSchema"),
        ("LimiterCeilingLine", "LimiterCeilingLineSchema"),
        ("OverlayStateLine", "OverlayStateLineSchema"),
        ("LiveInputLine", "LiveInputLineSchema"),
        ("GpuLine", "GpuLineSchema"),
    ];
    let mut missing = Vec::new();
    for (rust, ts) in pairs {
        let fields = declared_fields(rust);
        assert!(
            !fields.is_empty(),
            "{rust}: no fields read: the parser is wrong, not the schema"
        );
        let block = ts_schema_block(ts);
        for f in fields {
            if !block.contains(&format!("{f}:")) {
                missing.push(format!("{rust}.{f} (not in {ts})"));
            }
        }
    }
    assert!(
        missing.is_empty(),
        "tick fields the control plane would refuse: {missing:?}"
    );
    // The parser reads what it should: the field that slipped is among them.
    assert!(declared_fields("EngineTelemetry").contains(&"masterSpectrumDb".to_string()));
}

// ---------------------------------------------------------------------------
// Shared per-command payload fixtures (hardening N10)
// ---------------------------------------------------------------------------

/// The command names `protocol.ts` declares in `CommandPayloadSchemas`,
/// scraped from the lines that open each entry (comments excluded: they
/// never start a line with a quote).
fn ts_schema_commands() -> BTreeSet<String> {
    let ts = ts_protocol();
    let start = ts
        .find("CommandPayloadSchemas = {")
        .expect("TypeScript has CommandPayloadSchemas");
    let block = &ts[start..];
    let block = &block[..block.find("} as const;").expect("schema map terminates")];
    let mut out = BTreeSet::new();
    for line in block.lines() {
        let line = line.trim_start();
        if let Some(rest) = line.strip_prefix('"') {
            if let Some(end) = rest.find('"') {
                let name = &rest[..end];
                // A command entry, not any quoted string at a line start:
                // dotted name, then the schema colon.
                let after = rest[end + 1..].trim_start();
                if name.contains('.') && after.starts_with(':') {
                    out.insert(name.to_string());
                }
            }
        }
    }
    out
}

/// The fixture in `tests/fixtures/command_payloads.json`, Rust's half of
/// the mirror (the control plane's half is `payload-fixtures.test.ts`,
/// which asserts each valid payload parses under its zod schema and each
/// invalid one is refused). Rust has no per-command payload types for
/// the client commands — the engine parses payloads ad-hoc — so this
/// half pins what this crate owns: the fixture's command set is exactly
/// the TypeScript schema map's and exactly `command::ALL`, every command
/// carries a named valid and invalid case, and every case payload is an
/// object. `view.take`'s directive payload keeps its own typed fixture
/// (`take_payloads.json` above); this file carries its client payload.
#[test]
fn command_payload_fixtures_cover_the_command_surface() {
    let path = repo_root().join("crates/nbe-protocol/tests/fixtures/command_payloads.json");
    let fixture: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(path).expect("the fixture is readable"))
            .expect("the fixture is JSON");
    let commands = fixture["commands"]
        .as_object()
        .expect("the fixture has a commands object");
    let fixture_names: BTreeSet<String> = commands.keys().cloned().collect();
    assert_eq!(
        fixture_names,
        ts_schema_commands(),
        "the fixture and CommandPayloadSchemas name different command sets"
    );
    let rust_names: BTreeSet<String> = command::ALL.iter().map(|s| s.to_string()).collect();
    assert_eq!(
        fixture_names, rust_names,
        "the fixture and command::ALL name different command sets"
    );
    assert!(fixture_names.len() >= 60, "the fixture is not empty");
    for (name, cases) in commands {
        let valid = cases["valid"].as_array().expect("valid cases");
        let invalid = cases["invalid"].as_array().expect("invalid cases");
        assert!(
            !valid.is_empty() && !invalid.is_empty(),
            "{name}: needs a valid and an invalid case"
        );
        for case in valid.iter().chain(invalid.iter()) {
            assert!(
                case["name"].as_str().is_some_and(|n| !n.is_empty()),
                "{name}: every case is named"
            );
            assert!(
                case["payload"].is_object(),
                "{name} / {}: the payload is an object",
                case["name"]
            );
        }
    }
}
