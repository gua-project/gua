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
