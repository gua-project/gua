use gua_sdk::{
    Action, Gesture, Inputs, Node, Profile, Result, Runtime, Source, Value, json, testing::*,
};
use std::{
    fs,
    path::Path,
    thread,
    time::{Duration, Instant},
};

pub fn exchange(dir: &Path, managed: bool) -> Result<()> {
    use gua_sdk::distribution::{resource, validate_json};
    assert!(validate_json(
        "testing-command-v1.schema.json",
        r#"{"op":"act","selector":{"id":{"value":"start"}},"action":"click"}"#
    )?);
    assert!(!validate_json(
        "testing-command-v1.schema.json",
        r#"{"op":"act","selector":{"id":"start"},"action":"click"}"#
    )?);
    assert!(resource("viewer-version.json")?.contains("sourceCommit"));
    let wait = Wait::new(Duration::from_secs(3));
    let host = TestHost::new()?;
    let start = Locator::id("start");
    host.frame(
        "title",
        &[Node {
            bounds: [0., 0., 40., 20.],
            ..Node::button("start", "Start")
        }],
    )?;
    let request = if managed {
        let recording = Recording::load(&dir.join("managed.json"))?;
        assert_eq!(recording.document()["steps"].as_array().unwrap().len(), 1);
        host.client.replay_async(
            recording.document().to_string(),
            json!({}),
            json!({}),
            &wait,
        )?
    } else {
        start.act_async(&host.client, Gesture::Click, &wait)?
    };
    let limit = Instant::now() + wait.timeout;
    let pending = loop {
        if let Some(action) = host.context.consume(Action::Click, Some("start"))? {
            break action;
        }
        assert!(Instant::now() < limit, "no accepted action");
        thread::sleep(Duration::from_millis(1));
    };
    assert_eq!(pending.id(), 1);
    thread::sleep(Duration::from_millis(10));
    assert!(
        !request.is_finished(),
        "the receipt alone cannot complete the test"
    );
    host.frame(
        "game",
        &[Node {
            bounds: [0., 0., 40., 20.],
            ..Node::new("ready", "text", "Ready")
        }],
    )?;
    pending.succeed("")?;
    let result = request.join()?;
    assert_eq!(result.request_id(), 1);
    Locator::id("ready").resolve(&host.client, &wait)?;
    let ui = host.client.tree(&wait)?.to_string();
    let png = fs::read(dir.join("frame.png"))?;
    if managed {
        super::confirmed_steps(result.details(), &[1]);
        let baseline = fs::read_to_string(dir.join("managed-baseline.json"))?;
        snapshot(&ui, None, Some(&baseline), &json!({}))?.require_match()?;
        let expected = fs::read(dir.join("managed-frame.png"))?;
        let pixels = compare_png(Some(&expected), &png, &json!({}))?;
        pixels.require_match()?;
        assert_eq!(pixels.details()["comparedPixels"], 1);
        assert_eq!(pixels.details()["differentPixels"], 0);
        let data = TraceData::read(&dir.join(fs::read_to_string(dir.join("managed-trace-id"))?))?;
        assert!(data.issues.is_empty(), "{:?}", data.issues);
        assert_eq!(data.manifest["quality"]["issues"], json!([]));
        assert_eq!(data.manifest["primaryOutcome"], "passed");
        assert_eq!(data.events.len(), 11);
        assert_eq!(data.events[2]["type"], "request.completion");
        assert_eq!(data.events[2]["data"]["request"]["requestId"], "1");
        assert_eq!(data.events[2]["data"]["hostConfirmed"], true);
        assert_eq!(data.blobs.len(), 6);
        let projection =
            |index: usize| &data.blobs[data.events[index]["data"]["blob"].as_str().unwrap()];
        assert_eq!(data.events[5]["type"], "observation");
        assert_eq!(data.events[5]["data"]["availability"], "available");
        assert_eq!(projection(5)["screen"], "game");
        assert_eq!(data.events[6]["data"]["schema"], "gua.trace.recording.v1");
        assert!(validate_json(
            "trace-recording.schema.json",
            &projection(6).to_string()
        )?);
        assert_eq!(
            data.events[7]["data"]["schema"],
            "gua.recording.references.v1"
        );
        assert_eq!(projection(7)["steps"].as_array().unwrap().len(), 1);
        assert_eq!(projection(7)["steps"][0]["requestId"], "1");
        assert_eq!(data.events[8]["type"], "observation");
        assert_eq!(data.events[8]["data"]["channel"], "observe");
        let before = projection(8);
        assert_eq!(before["entries"].as_array().unwrap().len(), 1);
        assert_eq!(before["entries"][0]["value"]["value"], 5);
        assert_eq!(before["catalogs"], json!([{}]));
        assert_eq!(data.events[9]["type"], "observation.change");
        assert!(validate_json(
            "trace.schema.json",
            &data.events[9].to_string()
        )?);
        let delta = &data.events[9]["data"];
        assert_eq!(delta["change"], "changed");
        assert_eq!(delta["continuity"], "continuous");
        assert!(delta["intervalId"].is_string());
        assert_eq!(
            delta["intervalId"],
            data.events[8]["data"]["metadata"]["intervalId"]
        );
        assert_eq!(delta["received"]["before"]["value"], 5);
        assert_eq!(delta["received"]["after"]["value"], 6);
        assert!(delta["received"]["registrationId"].is_string());
        assert!(
            data.blobs
                .values()
                .any(|v| v == &json!({"label":"[redacted]","private":{"redacted":true}}))
        );
        let plan = TimedSegment::load(&dir.join("managed-timed.json"))?;
        assert_eq!(plan.document()["inputs"].as_array().unwrap().len(), 3);
        assert_eq!(plan.document()["inputs"][1]["secretKey"], "phrase");
        let timed = data
            .blobs
            .values()
            .find(|v| v["result"].is_object())
            .unwrap();
        assert!(validate_json(
            "timed-segment-result-v1.schema.json",
            &timed.to_string()
        )?);
        TimedResult::parse(&timed.to_string())?.require_success()?;
        assert_eq!(timed["result"]["inputs"].as_array().unwrap().len(), 3);
        assert_eq!(timed["result"]["inputs"][2]["requestId"], "3");
        println!("Rust read C# Trace and both baselines and replayed the managed recording");
        return Ok(());
    }
    assert_eq!(result.details()["hostConfirmed"], true);
    let mut semantic = Baseline::new(dir.join("native-baseline.json"), dir.join("artifacts"));
    let missing = semantic.semantic(&ui, None, &json!({}))?;
    assert_eq!(missing.report.matched(), Some(false));
    assert!(!semantic.path.exists());
    semantic.mode = BaselineMode::Update;
    assert!(semantic.semantic(&ui, None, &json!({}))?.updated);
    let mut visual = Baseline::new(dir.join("native-frame.png"), dir.join("visual"));
    visual.mode = BaselineMode::Update;
    assert!(visual.visual(&png, &json!({}))?.updated);
    let mut recording = Recording::default();
    recording.append(&result, Duration::ZERO, None, None)?;
    recording.save(&dir.join("native.json"))?;
    let fixture: gua_sdk::Json = fs::read_to_string(dir.join("testing-v1.json"))?.parse()?;
    for (name, count) in [("mixed", 2), ("mcpRecording", 3)] {
        let v2 = Recording::parse(&fixture[name].to_string())?;
        assert_eq!(v2.document()["schemaVersion"], 2);
        assert_eq!(v2.document()["steps"].as_array().unwrap().len(), count);
        let path = dir.join(format!("{name}.json"));
        v2.save(&path)?;
        assert_eq!(Recording::load(&path)?.document(), &fixture[name]);
    }
    let mut trace = Trace::new(
        dir,
        &json!({"captureMode":"streaming","savePolicy":"always","secrets":["fixture-secret"]}),
    )?;
    let step = trace.begin("action", "Start")?;
    trace.action(&step, "game", &Ok(result))?;
    trace.attach(
        &step,
        "consumer.v1",
        &json!({"label":"fixture-secret","private":{"sensitive":true,"value":"hidden"}}),
        false,
    )?;
    trace.end(&step, "passed")?;
    let status = trace.complete("passed")?;
    assert_eq!(status["saved"], true);
    assert_eq!(status["lastSequence"], 5);
    fs::write(dir.join("trace-id"), trace.id())?;
    let data = TraceData::read(&dir.join(trace.id()))?;
    assert!(data.issues.is_empty(), "{:?}", data.issues);
    assert_eq!(data.events.len(), 5);
    let mut observations = Trace::new(dir, &json!({"savePolicy":"always"}))?;
    let step = observations.begin("assertion", "After completion")?;
    let scope = TreeCapture {
        profile: Profile::Debug,
        channel: "ui",
        source: "game",
        reason: "after",
        expected_epoch: Some(1),
    };
    observations.tree(&step, scope, || host.context.tree())?;
    observations.tree(
        &step,
        TreeCapture {
            channel: "world",
            ..scope
        },
        || host.context.world(),
    )?;
    observations.recording(&step, Profile::Debug, &recording)?;
    let owner = host.context.observe_owner(Source::World)?;
    let score = owner.property("score", true, false)?;
    score.notify(&Value::parse(r#"{"type":"integer","value":5}"#, None)?)?;
    let mut cursor = observations.watch_observations(&step, "before", &host.context)?;
    score.notify(&Value::parse(r#"{"type":"integer","value":6}"#, None)?)?;
    assert_eq!(cursor.poll(&step, "input-complete", &wait)?, 1);
    drop(cursor);
    observations.end(&step, "passed")?;
    assert_eq!(observations.complete("passed")?["saved"], true);
    fs::write(dir.join("observation-trace-id"), observations.id())?;
    let mut runtime = Runtime::new()?;
    runtime.enable_inputs(
        Inputs {
            keyboard: true,
            text: true,
            ..Default::default()
        },
        || {},
    )?;
    runtime.publish("timed", &[])?;
    let plan = TimedSegment::load(&dir.join("timed-testing-v1.json"))?;
    plan.save(&dir.join("native-timed.json"))?;
    let evidence = plan.run(
        &mut runtime,
        Profile::Debug,
        None,
        |k| (k == "phrase").then(|| json!("private-input")),
        |_| false,
        |host| {
            while let Some(request) = host.consume_input()? {
                request.succeed()?;
            }
            Ok(())
        },
    )?;
    evidence.require_success()?;
    let mut timed = Trace::new(dir, &json!({"savePolicy":"always"}))?;
    let step = timed.begin("action", "Timed")?;
    evidence.attach(&mut timed, &step)?;
    timed.end(&step, "passed")?;
    assert_eq!(timed.complete("passed")?["saved"], true);
    fs::write(dir.join("timed-trace-id"), timed.id())?;
    println!("Rust saved one confirmed action, Trace and semantic/PNG baselines");
    Ok(())
}
