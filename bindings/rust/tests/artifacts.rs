#![cfg(feature = "testing")]
use gua_sdk::{Json, Result, json, testing::*};
use std::{fs, path::PathBuf};

fn fixture() -> Json {
    serde_json::from_str(include_str!("../../../protocol/fixtures/testing-v1.json")).unwrap()
}

#[test]
fn diagnostics_import_pairs_only_enqueued_history_and_omits_private_values() -> Result<()> {
    let history = json!({"revision":1, "operations":[
        {"action":"set_value","nodeId":"pass","phase":"enqueued","sequence":1,"elapsedMilliseconds":5,
         "requestId":8,"sensitive":true,"value":"never-record"},
        {"action":"set_value","nodeId":"pass","phase":"consumed","sequence":2,"requestId":8,"value":"never-record"},
        {"action":"click","nodeId":"go","phase":"enqueued","sequence":3,"elapsedMilliseconds":20,"requestId":9}],
        "events":[{"phase":"observed","sequence":7,"revision":2,"requestId":8},
        {"phase":"observed","action":"press_key","sequence":22,"key":"Enter","modifiers":1}]});
    let (recording, summary) = Recording::import_diagnostics(&history.to_string())?;
    assert_eq!(
        summary,
        json!({"paired":1,"unpaired":2,"legacyTiming":true,"stepCount":3})
    );
    let rows = recording.document()["steps"].as_array().unwrap();
    assert_eq!(rows.len(), 3);
    assert_eq!(rows[0]["eventId"], 7);
    assert_eq!(rows[0]["postRevision"], 2);
    assert_eq!(rows[0]["secretKey"], "request-8");
    assert_eq!(rows[1]["relativeMilliseconds"], 15);
    assert_eq!(rows[1]["eventId"], 0);
    assert_eq!(rows[2]["target"]["currentFocus"], true);
    assert!(!recording.document().to_string().contains("never-record"));
    Ok(())
}
fn bytes(v: &Json) -> Vec<u8> {
    serde_json::from_value(v.clone()).unwrap()
}

struct Temp(PathBuf);
impl Temp {
    fn new(name: &str) -> Self {
        let parent = std::env::temp_dir();
        #[cfg(not(windows))]
        let parent = parent.canonicalize().unwrap();
        let path = parent.join(format!(
            "gua-rust-{}-{name}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir(&path).unwrap();
        Self(path)
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn normalized_snapshot_matches_dotnet_fixture_without_rounding_or_retaining_secrets() -> Result<()>
{
    let f = fixture();
    let (ui, world, baseline) = (
        f["ui"].to_string(),
        f["world"].to_string(),
        f["baseline"].to_string(),
    );
    let compared = snapshot(&ui, Some(&world), Some(&baseline), &f["options"])?;
    assert_eq!(compared.matched(), Some(false));
    assert_eq!(compared.require_match().unwrap_err().code, status::FAILED);
    assert_eq!(compared.details()["reason"], "semantic_difference");
    assert_eq!(compared.details()["differences"], f["differences"]);
    assert_eq!(compared.details()["actual"], f["normalized"]);
    assert!(compared.text()?.ends_with('\n'));
    assert_eq!(
        serde_json::from_slice::<Json>(compared.bytes())?,
        f["normalized"]
    );
    assert!(!compared.details().to_string().contains("secret"));
    assert!(!compared.text()?.contains("secret"));
    let invalid = json!({"rules":[{"path":"/ui/nodes/0/value","action":"mask"}]});
    assert_eq!(
        snapshot(&ui, None, None, &invalid).unwrap_err().code,
        status::INVALID_RULE
    );
    let dir = Temp::new("semantic");
    let mut baseline = Baseline::new(dir.0.join("menu/default.json"), dir.0.join("runs"));
    let missing = baseline.semantic(&ui, Some(&world), &f["options"])?;
    assert!(missing.require_match().is_err() && !baseline.path.exists());
    assert_eq!(missing.report.details()["reason"], "baseline_missing");
    baseline.mode = BaselineMode::Update;
    let update = baseline.semantic(&ui, Some(&world), &f["options"])?;
    assert!(update.updated);
    assert_eq!(fs::read(&baseline.path)?, compared.bytes());
    baseline.mode = BaselineMode::Compare;
    let matched = baseline.semantic(&ui, Some(&world), &f["options"])?;
    matched.require_match()?;
    assert_eq!(matched.report.details()["differences"], json!([]));
    assert_ne!(update.directory, matched.directory);
    for file in fs::read_dir(matched.directory)? {
        assert!(!fs::read_to_string(file?.path())?.contains("secret"));
    }
    Ok(())
}

#[test]
fn rgba_and_png_baselines_share_masks_thresholds_and_diffs() -> Result<()> {
    let f = fixture();
    let pixels = &f["pixels"];
    let a = bytes(&pixels["actual"]);
    let b = bytes(&pixels["expected"]);
    let expected = Rgba {
        pixels: &b,
        width: 3,
        height: 1,
    };
    let actual = Rgba {
        pixels: &a,
        ..expected
    };
    let mut options = json!({"pixelThreshold":pixels["threshold"],"maxDifferentPixelRatio":pixels["maxRatio"],"masks":pixels["masks"]});
    let report = compare_rgba(Some(expected), actual, &options)?;
    report.require_match()?;
    assert_eq!(report.details()["comparedPixels"], pixels["compared"]);
    assert_eq!(report.details()["differentPixels"], pixels["different"]);
    assert_eq!(report.details()["differentPixelRatio"], pixels["ratio"]);
    assert_eq!(report.bytes(), bytes(&pixels["diff"]));
    options["maxDifferentPixelRatio"] = json!(0.49);
    let fail = compare_rgba(Some(expected), actual, &options)?;
    assert_eq!(fail.matched(), Some(false));
    assert_eq!(fail.details()["reason"], "pixel_difference");
    assert_eq!(
        compare_rgba(
            None,
            Rgba {
                pixels: &a[1..],
                ..actual
            },
            &options
        )
        .unwrap_err()
        .code,
        status::INVALID
    );
    let mismatch = compare_rgba(
        Some(expected),
        Rgba {
            width: 1,
            height: 3,
            ..actual
        },
        &options,
    )?;
    assert_eq!(mismatch.details()["reason"], "dimension_mismatch");
    assert!(mismatch.bytes().is_empty());
    let dir = Temp::new("png");
    let png = bytes(&f["png"]);
    let mut baseline = Baseline::new(dir.0.join("frame/default.png"), dir.0.join("runs"));
    assert!(baseline.visual(&png, &json!({}))?.require_match().is_err());
    assert!(!baseline.path.exists());
    baseline.mode = BaselineMode::Update;
    assert!(baseline.visual(&png, &json!({}))?.updated);
    baseline.mode = BaselineMode::Compare;
    let same = baseline.visual(&png, &json!({}))?;
    same.require_match()?;
    assert_eq!(same.report.details()["comparedPixels"], 1);
    assert_eq!(same.report.details()["differentPixels"], 0);
    assert_eq!(
        fs::read(same.directory.join("diff.png"))?,
        same.report.bytes()
    );
    assert!(compare_png(None, &png[..12], &json!({})).is_err());
    let mut image = json!({"dataUri":format!("data:image/png;base64,{}",base64::Engine::encode(&base64::engine::general_purpose::STANDARD,&png)),"width":1,"height":1});
    assert_eq!(screenshot_png(&image)?, png);
    image["width"] = 2.into();
    assert!(screenshot_png(&image).is_err());
    Ok(())
}

#[test]
fn recording_preflight_and_sensitive_redaction_match_the_shared_fixture() -> Result<()> {
    let fixture = fixture();
    for (key, version, count) in [("recording", 1, 2), ("mixed", 2, 2), ("mcpRecording", 2, 3)] {
        let raw = fixture[key].to_string();
        let report = validate_recording(&raw)?;
        assert_eq!(
            report.details(),
            &json!({"schemaVersion":version,"stepCount":count})
        );
        assert_eq!(Recording::parse(&raw)?.document(), &fixture[key]);
    }
    let mut invalid = fixture["recording"].clone();
    invalid["steps"][0]["arguments"] = json!({"value":"secret"});
    assert_eq!(
        validate_recording(&invalid.to_string()).unwrap_err().code,
        status::INVALID
    );
    assert_eq!(
        validate_recording(r#"{"schemaVersion":1,"schemaVersion":1,"steps":[]}"#)
            .unwrap_err()
            .code,
        status::INVALID
    );
    assert_eq!(
        redact(&fixture["traceData"], &fixture["secrets"], false)?,
        fixture["redacted"]
    );
    let overlap = &fixture["overlap"];
    assert_eq!(
        redact(&overlap["input"], &overlap["secrets"], false)?,
        overlap["expected"]
    );
    assert!(redact(&json!({"foo":1,"bar":2}), &json!(["foo", "bar"]), false).is_err());
    assert_eq!(
        redact(&fixture["traceData"], &json!([]), true)?,
        "[redacted]"
    );
    Ok(())
}

#[cfg(feature = "schemas")]
#[test]
fn capture_failure_alone_retains_a_passing_trace_and_never_runs_a_denied_getter() -> Result<()> {
    use gua_sdk::Profile;
    let root = Temp::new("quality");
    for (channel, reason) in [
        ("attachment", "profile-mismatch"),
        ("attachment", "attachment-failed"),
        ("attachment", "attachment-invalid"),
        ("screenshot", "screenshot-unavailable"),
    ] {
        let mut trace = Trace::new(&root.0, &json!({}))?;
        let step = trace.begin("assertion", "capture")?;
        let result = match reason {
            "profile-mismatch" => trace.capture(&step, Profile::Player, "example", || {
                panic!("unauthorized read")
            }),
            "attachment-failed" => trace.capture(&step, Profile::Debug, "example", || {
                Ok(serde_json::from_str("not-json")?)
            }),
            "attachment-invalid" => {
                trace.capture(&step, Profile::Debug, "gua.diagnostics.v1", || {
                    Ok(json!({"private":"not-for-trace"}))
                })
            }
            _ => trace.screenshot(&step, "ui", &json!({"dataUri":"not-for-trace"}), false),
        };
        assert!(result.is_err());
        trace.end(&step, "passed")?;
        let summary = trace.complete("passed")?;
        assert_eq!(summary["saved"], true, "{reason}: {summary}");
        let read = TraceData::read(&root.0.join(trace.id()))?;
        assert_eq!(read.manifest["primaryOutcome"], "passed");
        assert_eq!(read.manifest["quality"]["issues"], json!([reason]));
        assert_eq!(read.events.len(), 3);
        assert_eq!(read.events[1]["type"], "capture.failure");
        assert_eq!(read.events[1]["stepId"], step);
        assert_eq!(read.events[1]["data"]["channel"], channel);
        assert_eq!(read.events[1]["data"]["reason"], reason);
        assert!(read.blobs.is_empty());
        assert!(!format!("{read:?}").contains("not-for-trace"));
    }
    Ok(())
}

#[cfg(feature = "schemas")]
#[test]
fn capture_failure_is_correlated_with_full_or_stopped_trace() -> Result<()> {
    use gua_sdk::Profile;
    let root = Temp::new("capture-limit");
    for full in [false, true] {
        let mut trace = Trace::new(
            &root.0,
            &json!({"maxAttachmentBytes":8,"maxArtifactBytes":1024}),
        )?;
        let step = trace.begin("mark", "limit")?;
        if full {
            trace.record(&step, "padding", &json!("x".repeat(420)), false)?;
        }
        let err = trace
            .capture(&step, Profile::Debug, "example", || {
                Ok(json!("exceeds-limit"))
            })
            .unwrap_err();
        assert_eq!(err.code, status::STORAGE);
        let summary = trace.complete("passed")?;
        assert_eq!(summary["saved"], true);
        let read = TraceData::read(&root.0.join(trace.id()))?;
        let issues = read.manifest["quality"]["issues"].as_array().unwrap();
        assert!(
            issues.contains(&json!("attachment-unavailable")),
            "{issues:?}"
        );
        assert!(issues.len() <= 64);
        assert_eq!(read.events.len(), 2);
        if full {
            assert!(issues.contains(&json!(format!(
                "capture-failure:{step}:attachment:attachment-unavailable"
            ))));
        } else {
            assert_eq!(read.events[1]["type"], "capture.failure");
            assert_eq!(read.events[1]["data"]["reason"], "attachment-unavailable");
        }
        assert!(read.blobs.is_empty());
    }
    Ok(())
}

#[test]
fn lifecycle_skips_old_requests_deduplicates_and_preserves_late_completion() -> Result<()> {
    use gua_sdk::{Action, Gesture, Node};
    let tmp = Temp::new("lifecycle");
    let host = TestHost::new()?;
    let ctx = &host.context;
    host.frame("menu", &[Node::button("start", "Start")])?;
    let old = ctx.enqueue(Some("start"), Gesture::Click)?;
    ctx.consume(Action::Click, Some("start"))?
        .unwrap()
        .succeed("")?;
    assert!(ctx.poll(Some(old))?.unwrap().succeeded);
    let mut trace = Trace::new(&tmp.0, &json!({}))?;
    let mut watcher = trace.watch(ctx)?;
    watcher.add_client(&host.client, &Wait::default())?;
    assert_eq!(watcher.capture()?, 0);
    let step = watcher.trace().begin("action", "Start")?;
    let epoch = ctx.status()?["sessionEpoch"].as_u64().unwrap();
    let request = ctx.enqueue(Some("start"), Gesture::Click)?;
    assert_eq!(request, 2);
    let pending = ctx.consume(Action::Click, Some("start"))?.unwrap();
    watcher.correlate(&step, epoch, request, None)?;
    assert_eq!(watcher.capture()?, 2);
    watcher.trace().end(&step, "unknown")?;
    pending.succeed("")?;
    assert_eq!(watcher.capture()?, 1);
    assert_eq!(watcher.capture()?, 0);
    let outcome = ctx.poll(Some(request))?.unwrap();
    assert!(outcome.succeeded);
    assert_eq!(outcome.request_id, request);
    let raw = ctx.enqueue(Some("start"), Gesture::Click)?;
    ctx.consume(Action::Click, Some("start"))?
        .unwrap()
        .fail(-1)?;
    assert_eq!(watcher.finish()?, 3);
    assert!(!ctx.poll(Some(raw))?.unwrap().succeeded);
    let primary = trace
        .assertion("verify", || {
            Deadline::new(&Wait::new(std::time::Duration::ZERO)).map(drop)
        })
        .unwrap_err();
    assert_eq!(
        (primary.operation, primary.code),
        ("deadline", status::TIMEOUT)
    );
    assert_eq!(trace.complete("failed")?["saved"], true);
    let data = TraceData::read(&tmp.0.join(trace.id()))?;
    assert_eq!(data.manifest["primaryOutcome"], "failed");
    let phases: Vec<_> = data
        .events
        .iter()
        .filter(|event| event["type"] == "request.phase")
        .collect();
    assert_eq!(phases.len(), 6);
    for (i, phase) in [
        "enqueue",
        "consume",
        "late-completion",
        "enqueue",
        "consume",
        "completion",
    ]
    .into_iter()
    .enumerate()
    {
        assert_eq!(phases[i]["data"]["phase"], phase);
        assert_eq!(
            phases[i]["data"]["request"]["requestId"],
            if i < 3 { "2" } else { "3" }
        );
        assert_eq!(phases[i]["data"]["request"]["sessionEpoch"], "1");
        assert_eq!(phases[i]["stepId"] == step, i < 3);
    }
    assert_eq!(phases[2]["data"]["result"]["result"]["succeeded"], true);
    let endings: Vec<_> = data
        .events
        .iter()
        .filter(|event| event["type"] == "step.end")
        .collect();
    assert_eq!(endings.len(), 3);
    assert_eq!(endings[0]["data"]["outcome"], "unknown");
    assert_eq!(endings[1]["data"]["outcome"], "failed");
    assert_eq!(endings[2]["data"]["outcome"], "unknown");
    let mut player = Trace::new(&tmp.0, &json!({"profile":"player"}))?;
    assert_eq!(player.watch(ctx).err().unwrap().code, status::REJECTED);
    assert!(
        player.complete("passed")?["quality"]["issues"]
            .as_array()
            .unwrap()
            .contains(&json!("profile-mismatch"))
    );
    Ok(())
}

#[test]
fn lifecycle_records_only_host_confirmed_releases_and_tracks_input_owners() -> Result<()> {
    use gua_sdk::{Input, InputKind, Inputs, Operation, Profile, Runtime};
    let tmp = Temp::new("trace-input");
    let mut trace = Trace::new(&tmp.0, &json!({"savePolicy":"always"}))?;
    let mut rt = Runtime::new()?;
    rt.enable_inputs(
        Inputs {
            keyboard: true,
            ..Inputs::default()
        },
        || {},
    )?;
    let session = rt.input_session(Profile::Debug)?;
    let epoch = rt.status()?["sessionEpoch"].as_u64().unwrap();
    let owner = session.owner();
    let mut watch = trace.watch(&rt)?;
    let mut key = Input::new(InputKind::Keyboard, Operation::Down, "Space");
    key.value = json!(true);
    key.lease_ms = 100;
    let id = session.send(&key, None)?;
    let step = watch.trace().begin("action", "hold")?;
    watch.correlate(&step, epoch, id, Some(owner))?;
    rt.consume_input()?.unwrap().succeed()?;
    assert_eq!(watch.capture()?, 5);
    let receipt = session.poll(id)?.unwrap();
    assert_eq!(receipt["succeeded"], true);
    watch.trace().end(&step, "passed")?;
    assert_eq!(rt.tick_leases(100.)?, 1);
    let cleanup = rt.consume_input()?.unwrap();
    assert_eq!(cleanup.owner, owner);
    assert_eq!(cleanup.operation, Operation::Release);
    cleanup.succeed()?;
    assert_eq!(watch.capture()?, 5);
    let next = session.send(&key, None)?;
    rt.consume_input()?.unwrap().succeed()?;
    assert_eq!(session.poll(next)?.unwrap()["succeeded"], true);
    assert_eq!(watch.capture()?, 5);
    drop(session);
    let cleanup = rt.consume_input()?.unwrap();
    assert_eq!(cleanup.operation, Operation::ReleaseAll);
    cleanup.fail(-1)?;
    assert_eq!(watch.finish()?, 4);
    trace.complete("failed")?;
    let data = TraceData::read(&tmp.0.join(trace.id()))?;
    let phases: Vec<_> = data
        .events
        .iter()
        .filter(|e| e["type"] == "request.phase")
        .map(|e| &e["data"])
        .collect();
    assert_eq!(
        phases
            .iter()
            .map(|p| p["phase"].as_str().unwrap())
            .collect::<Vec<_>>(),
        [
            "enqueue",
            "consume",
            "hold-pending",
            "completion",
            "hold-started",
            "lease-expired",
            "release-requested",
            "consume",
            "completion",
            "release-confirmed",
            "enqueue",
            "consume",
            "hold-pending",
            "completion",
            "hold-started",
            "owner-disconnected",
            "release-requested",
            "consume",
            "completion"
        ]
    );
    assert_eq!(phases[18]["result"]["result"]["succeeded"], false);
    for phase in phases {
        assert_eq!(phase["result"]["ownerId"], owner.to_string());
        assert!(
            phase["request"]["sourceId"]
                .as_str()
                .unwrap()
                .ends_with(&format!(":input:{owner}"))
        );
    }
    Ok(())
}

#[test]
fn lifecycle_remote_action_binds_one_receipt_to_one_caller_step() -> Result<()> {
    use gua_sdk::{Action, Gesture, Node, Runtime};
    use std::{
        net::TcpListener,
        thread,
        time::{Duration, Instant},
    };
    let tmp = Temp::new("remote-journal");
    let port = TcpListener::bind("127.0.0.1:0")?.local_addr()?.port();
    let (stop, done) = std::sync::mpsc::channel();
    let server = thread::spawn(move || -> Result<()> {
        let rt = Runtime::new()?;
        rt.publish("menu", &[Node::button("start", "Start")])?;
        rt.start_bridge(port)?;
        let now = Instant::now();
        loop {
            if let Some(action) = rt.consume(Action::Click, Some("start"))? {
                assert_eq!(action.id(), 1);
                rt.publish("game", &[])?;
                action.succeed("")?;
                break;
            }
            assert!(now.elapsed() < Duration::from_secs(8));
            thread::sleep(Duration::from_millis(1));
        }
        let _ = done.recv_timeout(Duration::from_secs(8));
        Ok(())
    });
    let wait = Wait::new(Duration::from_secs(4));
    let client = Deadline::new(&wait)?.connect_loopback(port, &[])?;
    let mut trace = Trace::new(&tmp.0, &json!({"savePolicy":"always"}))?;
    {
        let mut watcher = trace.watch_client(&client, &wait)?;
        let result = watcher.act("start", &Locator::id("start"), Gesture::Click, &wait)?;
        assert_eq!(result.details()["requestId"], 1);
        assert_eq!(result.details()["hostConfirmed"], true);
        assert_eq!(watcher.capture()?, 0);
        assert_eq!(client.tree(&wait)?["screen"], "game");
    }
    drop(client);
    let _ = stop.send(());
    server.join().unwrap()?;
    let manifest = trace.complete("passed")?;
    assert_eq!(manifest["quality"]["issues"], json!([]));
    let data = TraceData::read(&tmp.0.join(trace.id()))?;
    let events = data.events;
    assert_eq!(events.len(), 8);
    assert!(events.iter().all(|e| e["stepId"] == events[0]["stepId"]));
    assert_eq!(events[2]["type"], "request.correlated");
    assert_eq!(events[3]["type"], "request.completion");
    assert_eq!(events[4]["data"]["outcome"], "passed");
    for (event, phase) in events[5..].iter().zip(["enqueue", "consume", "completion"]) {
        assert_eq!(event["type"], "request.phase");
        assert_eq!(event["data"]["request"], events[2]["data"]);
        assert_eq!(event["data"]["phase"], phase);
    }
    Ok(())
}

#[test]
fn trace_observe_interval_keeps_numbers_and_sticky_gap_and_stale() -> Result<()> {
    use gua_sdk::{Profile, Reset, Runtime, Source, Value};
    let root = Temp::new("intervals");
    let mut t = Trace::new(&root.0, &json!({}))?;
    let step = t.begin("assertion", "Score")?;
    let rt = Runtime::new()?;
    rt.publish("game", &[])?;
    let owner = rt.observe_owner(Source::World)?;
    let score = owner.property("score", true, false)?;
    let set = |n: i64| {
        score.notify(&Value::parse(
            &json!({"type":"integer","value":n}).to_string(),
            None,
        )?)
    };
    set(1)?;
    let wait = Wait::default();
    let mut independent = rt.subscribe(Profile::Debug, true)?;
    let mut sub = t.watch_observations(&step, "before", &rt)?;
    let first = sub.interval_id().to_string();
    set(2)?;
    sub.snapshot(&step, "during", &wait)?;
    assert_eq!(sub.poll(&step, "after", &wait)?, 1);
    assert_eq!(sub.poll(&step, "empty", &wait)?, 0);
    assert_eq!(
        independent.poll()?["document"]["events"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    rt.observe_limits(1, 1024 * 1024)?;
    set(3)?;
    set(4)?;
    for _ in 0..2 {
        let err = sub.poll(&step, "overrun", &wait).unwrap_err();
        assert_eq!(err.code, status::UNCONFIRMED);
        assert_eq!(err.details["availability"], "gap");
    }
    let mut sub = sub.resubscribe(&step, "resynchronized", &wait)?;
    assert_ne!(sub.interval_id(), first);
    rt.reset(Reset::default())?;
    for _ in 0..2 {
        let err = sub.poll(&step, "reset", &wait).unwrap_err();
        assert_eq!(err.details["availability"], "stale");
    }
    t.end(&step, "passed")?;
    assert_eq!(t.complete("passed")?["saved"], true);
    assert_eq!(
        sub.snapshot(&step, "closed", &wait).unwrap_err().operation,
        "trace closed"
    );
    let data = TraceData::read(&root.0.join(t.id()))?;
    assert_eq!(data.events.len(), 10);
    assert_eq!(data.blobs.len(), 3);
    assert_eq!(data.manifest["primaryOutcome"], "passed");
    let before = &data.events[1]["data"];
    assert_eq!(before["metadata"]["intervalId"], first);
    assert!(before["metadata"]["publication"]["sequence"].is_string());
    assert_eq!(before["continuity"], "subscription-start");
    assert_eq!(data.events[2]["data"]["continuity"], "unverified");
    assert_eq!(data.events[3]["type"], "observation.change");
    #[cfg(feature = "schemas")]
    assert!(gua_sdk::distribution::validate_json(
        "trace.schema.json",
        &data.events[3].to_string()
    )?);
    let event = &data.events[3]["data"];
    assert_eq!(event["intervalId"], first);
    assert_eq!(event["continuity"], "continuous");
    assert_eq!(event["change"], "changed");
    assert!(event["received"]["ownerId"].is_string());
    assert_eq!(event["received"]["before"]["value"], 1);
    assert_eq!(event["received"]["after"]["value"], 2);
    assert_eq!(event["catalogs"], json!({}));
    for (index, reason) in [(4, "gap"), (5, "gap"), (7, "stale"), (8, "stale")] {
        let missing = &data.events[index]["data"];
        assert_eq!(missing["availability"], reason);
        assert!(missing.get("blob").is_none());
        assert!(
            data.manifest["quality"]["issues"]
                .as_array()
                .unwrap()
                .contains(&json!(format!("observe-{reason}")))
        );
    }
    assert_eq!(data.issues, ["observation-gap", "observation-stale"]);
    Ok(())
}

#[test]
fn trace_observe_remote_rejects_profile_mismatch_and_secret_changes() -> Result<()> {
    use gua_sdk::{Runtime, Source, Value};
    use std::net::TcpListener;
    let root = Temp::new("observe-secrets");
    let rt = Runtime::new()?;
    rt.publish("game", &[])?;
    let owner = rt.observe_owner(Source::World)?;
    let property = owner.property("item", true, false)?;
    let port = TcpListener::bind("127.0.0.1:0")?.local_addr()?.port();
    rt.start_bridge(port)?;
    let wait = Wait::default();
    let mut player = Trace::new(&root.0, &json!({"profile":"player"}))?;
    let step = player.begin("mark", "profile")?;
    let err = player
        .watch_remote(&step, "before", Client::loopback(port)?, &wait)
        .err()
        .unwrap();
    assert_eq!(err.details["availability"], "failed");
    player.end(&step, "passed")?;
    assert_eq!(player.complete("passed")?["saved"], true);
    let rejected = TraceData::read(&root.0.join(player.id()))?;
    assert!(rejected.blobs.is_empty());
    assert_eq!(rejected.issues, ["observation-failed"]);
    assert!(
        rejected.manifest["quality"]["issues"]
            .as_array()
            .unwrap()
            .contains(&json!("observe-failed"))
    );
    let mut trace = Trace::new(&root.0, &json!({"secrets":["private-game-value"]}))?;
    let step = trace.begin("mark", "secret")?;
    let mut sub = trace.watch_remote(&step, "before", Client::loopback(port)?, &wait)?;
    property.notify(&Value::parse(r#"{"type":"string","value":"ok"}"#, None)?)?;
    property.notify(&Value::parse(
        r#"{"type":"string","value":"private-game-value"}"#,
        None,
    )?)?;
    for _ in 0..2 {
        let err = sub.poll(&step, "after", &wait).unwrap_err();
        assert_eq!(err.details["availability"], "failed");
    }
    drop(sub);
    trace.end(&step, "passed")?;
    assert_eq!(trace.complete("passed")?["saved"], true);
    let data = TraceData::read(&root.0.join(trace.id()))?;
    assert_eq!(data.events.len(), 5);
    assert_eq!(data.blobs.len(), 1);
    assert_eq!(data.events[1]["data"]["availability"], "available");
    assert!(
        data.events
            .iter()
            .all(|e| e["type"] != "observation.change")
    );
    assert!(!format!("{data:?}").contains("private-game-value"));
    Ok(())
}

#[cfg(feature = "schemas")]
#[test]
fn trace_tree_capture_checks_profile_epoch_and_recording_references() -> Result<()> {
    use gua_sdk::{Node, Profile};
    let root = Temp::new("observations");
    let mut t = Trace::new(
        &root.0,
        &json!({"savePolicy":"always","secrets":["private-value"]}),
    )?;
    let host = TestHost::new()?;
    host.frame("visible", &[Node::button("go", "private-value")])?;
    let step = t.begin("assertion", "UI and World")?;
    let scope = TreeCapture {
        profile: Profile::Debug,
        channel: "ui",
        source: "host",
        reason: "before",
        expected_epoch: Some(1),
    };
    let ui = t.tree(&step, scope, || host.context.tree())?;
    let world = t.tree(
        &step,
        TreeCapture {
            channel: "world",
            ..scope
        },
        || host.context.world(),
    )?;
    assert_ne!(ui, world);
    t.record(
        &step,
        "assertion.evaluation",
        &json!({"observations":[ui,world],"passed":true}),
        false,
    )?;
    let recording = Recording::parse(&fixture()["recording"].to_string())?;
    t.recording(&step, Profile::Debug, &recording)?;
    let stale = t.tree(
        &step,
        TreeCapture {
            expected_epoch: Some(2),
            ..scope
        },
        || host.context.tree(),
    );
    assert_eq!(stale.unwrap_err().code, status::UNCONFIRMED);
    assert!(t.tree(&step, scope, || Ok(json!({}))).is_err());
    let uri = format!(
        "data:image/png;base64,{}",
        base64::Engine::encode(
            &base64::engine::general_purpose::STANDARD,
            bytes(&fixture()["png"])
        )
    );
    host.context.set_screenshot(&uri, 1, 1)?;
    let image = host.context.screenshot()?;
    assert_eq!(
        t.screenshot(&step, &ui, &image, false).unwrap_err().code,
        status::REJECTED
    );
    t.capture(&step, Profile::Debug, "gua.diagnostics.v1", || {
        host.context.diagnostics()
    })?;
    t.screenshot(&step, &ui, &image, true)?;
    t.end(&step, "passed")?;
    assert_eq!(t.complete("passed")?["saved"], true);
    let data = TraceData::read(&root.0.join(t.id()))?;
    assert_eq!(data.events.len(), 12);
    assert_eq!(data.issues, ["observation-stale", "observation-failed"]);
    assert_eq!(data.blobs.len(), 6);
    assert_eq!(data.events[8]["type"], "capture.failure");
    let diagnostic = &data.blobs[data.events[9]["data"]["blob"].as_str().unwrap()];
    assert!(diagnostic.get("screenshot").is_none());
    let authorized = &data.blobs[data.events[10]["data"]["blob"].as_str().unwrap()];
    assert_eq!(authorized["observationId"], ui);
    assert_eq!(authorized["screenshot"]["dataUri"], uri);
    assert_eq!(data.events[1]["data"]["host"]["sessionEpoch"], "1");
    assert_eq!(data.events[2]["data"]["channel"], "world");
    assert!(data.events[6]["data"]["blob"].is_null());
    assert!(data.events[7]["data"]["blob"].is_null());
    let refs = &data.blobs[data.events[5]["data"]["blob"].as_str().unwrap()]["steps"];
    assert_eq!(refs.as_array().unwrap().len(), 2);
    assert_eq!(
        refs[0]["requestId"],
        recording.document()["steps"][0]["requestId"]
            .as_u64()
            .unwrap_or(0)
            .to_string()
    );
    assert!(!format!("{data:?}").contains("private-value"));
    Ok(())
}

#[test]
fn trace_integrity_redaction_storage_and_interruption_are_independent() -> Result<()> {
    let root = Temp::new(&format!("trace-{}", "t".repeat(95)));
    let mut t = Trace::new(
        &root.0,
        &json!({"savePolicy":"always","secrets":["private"]}),
    )?;
    let step = t.begin("assertion", "private value </script><script>")?;
    t.attach(
        &step,
        "test.v1",
        &json!({"private":"private","s":{"sensitive":true,"value":"secret"}}),
        false,
    )?;
    t.end(&step, "failed")?;
    drop(t.write(json!({"op":"primary","outcome":"failed"}))?);
    let complete = t.complete("passed")?;
    assert_eq!(complete["saved"], true);
    let path = root.0.join(t.id());
    let data = TraceData::read(&path)?;
    assert!(data.issues.is_empty());
    assert_eq!(data.manifest["primaryOutcome"], "failed");
    assert_eq!(data.events.len(), 3);
    assert_eq!(data.blobs.len(), 1);
    assert!(!format!("{data:?}").contains("private"));
    assert!(!format!("{data:?}").contains("secret"));
    let html = String::from_utf8(data.render_html(1_000_000)?).unwrap();
    assert!(html.contains("Content-Security-Policy"));
    assert!(html.contains(r"\u003c/script>\u003cscript>"));
    assert_eq!(html.matches("</script>").count(), 2);
    assert!(data.render_html(html.len() - 1).is_err());
    fs::write(path.join(data.blobs.keys().next().unwrap()), "{}")?;
    let corrupt = TraceData::read(&path)?;
    assert_eq!(corrupt.issues, ["blob-hash-mismatch"]);
    assert!(corrupt.blobs.is_empty());
    let mut broken = Trace::new(&path.join("manifest.json"), &json!({"savePolicy":"always"}))?;
    let failure = broken.complete("passed").unwrap_err();
    assert_eq!(failure.code, status::STORAGE);
    assert_eq!(failure.details["saved"], false);
    assert_eq!(failure.details["primaryOutcome"], "passed");
    let abandoned = Trace::new(&root.0, &json!({}))?;
    let dir = root.0.join(abandoned.id());
    drop(abandoned);
    assert_eq!(
        TraceData::read(&dir)?.manifest["primaryOutcome"],
        "interrupted"
    );
    Ok(())
}
