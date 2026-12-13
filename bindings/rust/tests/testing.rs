#![cfg(feature = "testing")]
use gua_sdk::{
    Action, ActionRequest, Context, Gesture, Json, Node, Reset, Result, Runtime, json, testing::*,
};
use std::{
    future::Future,
    sync::Arc,
    task::{Context as TaskContext, Poll, Wake, Waker},
    thread,
    time::{Duration, Instant},
};

fn accept<'a>(host: &'a Context, kind: Action, node: &str) -> Result<ActionRequest<'a>> {
    let started = Instant::now();
    loop {
        if let Some(r) = host.consume(kind, Some(node))? {
            return Ok(r);
        }
        assert!(
            started.elapsed() < Duration::from_secs(2),
            "host did not receive the action"
        );
        thread::sleep(Duration::from_millis(1));
    }
}

#[test]
fn captures_a_new_frame_and_the_exact_host_png_over_loopback() -> Result<()> {
    use base64::{Engine, engine::general_purpose::STANDARD};
    use gua_sdk::Screenshot;
    let fixture: Json =
        serde_json::from_str(include_str!("../../../protocol/fixtures/testing-v1.json"))?;
    let png: Vec<u8> = serde_json::from_value(fixture["png"].clone())?;
    let uri = format!("data:image/png;base64,{}", STANDARD.encode(&png));
    let rt = Runtime::new()?;
    rt.publish("before", &[])?;
    let port = std::net::TcpListener::bind("127.0.0.1:0")?
        .local_addr()?
        .port();
    rt.start_bridge(port)?;
    let wait = Wait::new(Duration::from_secs(4));
    let client = Deadline::new(&wait)?.connect_loopback(port, &[])?;
    let pending = client.background(&wait, |c, w| c.capture(1, w))?;
    let start = Instant::now();
    let mut sent = None;
    while !pending.is_finished() && start.elapsed() < wait.timeout {
        rt.publish("after", &[])?;
        if let Some(req) = rt.consume_screenshot() {
            assert_eq!(req.after_frame, 1);
            sent = Some((req.request_id, req.session_epoch));
            req.complete(Screenshot::Image {
                data_uri: &uri,
                width: 1,
                height: 1,
            })?;
            break;
        }
        thread::sleep(Duration::from_millis(2));
    }
    let image = pending.join().inspect_err(|e| eprintln!("{}", e.details))?;
    let (request, epoch) = sent.expect("runtime did not receive a capture request");
    assert_ne!(request, 0);
    assert_eq!(image["requestId"], request);
    assert_eq!(image["sessionEpoch"], epoch);
    assert!(image["frameSequence"].as_u64().unwrap() > 1);
    assert_eq!(screenshot_png(&image)?, png);
    assert!(rt.consume_screenshot().is_none());
    Ok(())
}

#[test]
fn count_predicate_and_stability_require_distinct_published_frames() -> Result<()> {
    let host = TestHost::new()?;
    let publish = || host.frame("same", &[Node::button("ok", "OK")]);
    publish()?;
    let wait = Wait::default();
    let buttons = Locator::role("button");
    buttons.wait_for_minimum_count(&host.client, 1, &wait)?;
    buttons.expect_count(&host.client, &wait, |n| (1..=2).contains(&n))?;
    assert_eq!(
        host.client
            .wait_for_stable_snapshot(2, &Wait::new(Duration::from_millis(30)))
            .unwrap_err()
            .code,
        status::TIMEOUT
    );
    let pending = host
        .client
        .background(&wait, |client, w| client.wait_for_stable_snapshot(3, w))?;
    let start = Instant::now();
    while !pending.is_finished() && start.elapsed() < wait.timeout {
        publish()?;
        thread::sleep(Duration::from_millis(12));
    }
    assert!(pending.join()?["frameSequence"].as_u64().unwrap() >= 3);
    Ok(())
}

#[test]
fn lazy_queries_counts_ambiguity_and_auto_wait() -> Result<()> {
    let host = TestHost::new()?;
    let wait = Wait::default();
    let buttons = Locator::role("button");
    host.frame("before", &[])?;
    assert_eq!(buttons.query(&host.client, &wait)?["nodes"], json!([]));
    let start = Locator::id("start");
    let action = start.act_async(&host.client, Gesture::Click, &wait)?;
    host.frame(
        "disabled",
        &[Node {
            enabled: false,
            ..Node::button("start", "Start")
        }],
    )?;
    thread::sleep(Duration::from_millis(35));
    assert!(!action.is_finished());
    assert_eq!(host.context.status()?["pendingRequestCount"], 0);
    host.frame(
        "title",
        &[Node::button("start", "Start"), Node::button("quit", "Quit")],
    )?;
    let req = accept(&host.context, Action::Click, "start")?;
    assert_eq!(req.id(), 1);
    assert!(!action.is_finished());
    assert_eq!(host.client.tree(&wait).unwrap_err().code, status::REJECTED);
    req.succeed("")?;
    let completed = action.join()?;
    assert_eq!(completed.request_id(), 1);
    assert_eq!(completed.details()["succeeded"], true);
    assert_eq!(completed.details()["hostConfirmed"], true);
    let matches = buttons.wait_for_count(&host.client, 2, &wait)?;
    assert_eq!(matches["nodes"].as_array().unwrap().len(), 2);
    assert_eq!(
        buttons.resolve(&host.client, &wait).unwrap_err().code,
        status::AMBIGUOUS
    );
    assert_eq!(
        buttons.click(&host.client, &wait).unwrap_err().code,
        status::AMBIGUOUS
    );
    assert_eq!(host.context.status()?["pendingRequestCount"], 0);
    buttons
        .clone()
        .named("Start")
        .by_action(Action::Click)
        .expect(&host.client, &wait, |n| n["id"] == "start")?;
    host.frame("after", &[Node::text("finished", "Done")])?;
    start.wait_for_hidden(&host.client, &wait)?;
    assert_eq!(
        buttons.wait_for_count(&host.client, 0, &wait)?["nodes"],
        json!([])
    );
    let timeout = start
        .resolve(&host.client, &Wait::new(Duration::from_millis(25)))
        .unwrap_err();
    assert_eq!((timeout.code, timeout.request_id), (status::TIMEOUT, 0));
    assert_eq!(timeout.details["stage"], "resolve");
    Ok(())
}

struct ThreadWake(thread::Thread);
impl Wake for ThreadWake {
    fn wake(self: Arc<Self>) {
        self.0.unpark()
    }
}
#[test]
fn future_wakes_after_confirmation_and_abandonment_cancels_without_destroying_core() -> Result<()> {
    let host = TestHost::new()?;
    host.frame("title", &[Node::button("start", "Start")])?;
    let wait = Wait::new(Duration::from_secs(3));
    let start = Locator::id("start");
    let mut pending = std::pin::pin!(start.act_async(&host.client, Gesture::Click, &wait)?);
    let waker = Waker::from(Arc::new(ThreadWake(thread::current())));
    let mut cx = TaskContext::from_waker(&waker);
    let request = accept(&host.context, Action::Click, "start")?;
    assert!(matches!(pending.as_mut().poll(&mut cx), Poll::Pending));
    request.succeed("")?;
    let deadline = Instant::now() + wait.timeout;
    let report = loop {
        if let Poll::Ready(r) = pending.as_mut().poll(&mut cx) {
            break r?;
        }
        thread::park_timeout(Duration::from_millis(500));
        assert!(Instant::now() < deadline);
    };
    assert_eq!(report.request_id(), 1);
    let cancel = CancelToken::new()?;
    let task = start.act_async(
        &host.client,
        Gesture::Click,
        &wait.clone().cancelling(&cancel),
    )?;
    let request = accept(&host.context, Action::Click, "start")?;
    assert_eq!(request.id(), 2);
    drop(task);
    assert!(cancel.is_cancelled());
    assert_eq!(host.context.status()?["inFlightRequestCount"], 1);
    request.succeed("")?;
    let late = host.context.poll(Some(2))?.unwrap();
    assert!(late.succeeded && late.request_id == 2);
    let task = start.act_async(&host.client, Gesture::Click, &wait)?;
    let req = accept(&host.context, Action::Click, "start")?;
    assert_eq!(req.id(), 3);
    drop(req);
    let failed = task.join().unwrap_err();
    assert_eq!((failed.code, failed.request_id), (status::FAILED, 3));
    assert_eq!(failed.details["hostConfirmed"], true);
    assert_eq!(failed.details["hostError"], -8);
    drop(host.context);
    assert_eq!(host.client.tree(&wait)?["screen"], "title");
    assert_eq!(report.details()["requestId"], 1);
    let runtime = Runtime::new()?;
    assert_eq!(
        Client::local(&runtime).err().unwrap().code,
        status::UNSUPPORTED
    );
    Ok(())
}

#[test]
fn sensitive_steps_are_confirmed_redacted_and_replay_validates_every_step_before_dispatch()
-> Result<()> {
    let host = TestHost::new()?;
    host.frame("login", &[Node::new("secret", "textbox", "Password")])?;
    let wait = Wait::default();
    let password = Locator::id("secret");
    let task = password.act_async(
        &host.client,
        Gesture::SetValue {
            value: "sensitive-input",
            sensitive: true,
        },
        &wait,
    )?;
    let pending = accept(&host.context, Action::SetValue, "secret")?;
    assert_eq!(pending.value, "sensitive-input");
    assert!(pending.sensitive());
    pending.succeed("sensitive-input")?;
    let success = task.join()?;
    assert_eq!(success.details()["value"], "");
    let mut recording = Recording::default();
    assert_eq!(
        recording
            .append(&success, Duration::ZERO, None, None)
            .unwrap_err()
            .code,
        status::INVALID
    );
    recording.append(
        &success,
        Duration::from_millis(10),
        Some("login"),
        Some("visible:secret"),
    )?;
    assert!(
        recording
            .append(&success, Duration::ZERO, Some("login"), None)
            .is_err()
    );
    assert_eq!(recording.document()["steps"].as_array().unwrap().len(), 1);
    let doc = recording.document().to_string();
    assert!(!doc.contains("sensitive-input"));
    let missing = host
        .client
        .replay(&doc, &json!({}), &json!({}), &wait)
        .unwrap_err();
    assert_eq!(missing.request_id, 0);
    assert_eq!(missing.details["error"], "missing_secret");
    let mut bad = recording.document().clone();
    bad["steps"]
        .as_array_mut()
        .unwrap()
        .push(json!({"action":"click"}));
    let error = host
        .client
        .replay(
            &bad.to_string(),
            &json!({}),
            &json!({"login":"replay-input"}),
            &wait,
        )
        .unwrap_err();
    assert_eq!((error.code, error.request_id), (status::INVALID, 0));
    assert_eq!(host.context.status()?["pendingRequestCount"], 0);
    let task = host
        .client
        .replay_async(doc, json!({}), json!({"login":"replay-input"}), &wait)?;
    let pending = accept(&host.context, Action::SetValue, "secret")?;
    assert_eq!(pending.id(), 2);
    assert_eq!(pending.value, "replay-input");
    pending.succeed("")?;
    let report = task.join()?;
    assert_eq!(report.request_id(), 2);
    assert_eq!(report.details()["completedSteps"], 1);
    assert_eq!(report.details()["steps"].as_array().map(Vec::len), Some(1));
    assert_eq!(report.details()["steps"][0]["recordedRequestId"], 1);
    assert!(!report.details().to_string().contains("replay-input"));
    Ok(())
}

#[test]
fn session_keeps_primary_and_reports_dirty_teardown_then_cleans_the_inspected_epoch() -> Result<()>
{
    let host = TestHost::new()?;
    let session = TestSession::start(
        SessionTarget::Host(&host.context),
        SessionOptions {
            teardown: Some(Reset::default()),
            cleanup_after_leak: true,
            ..Default::default()
        },
    )?;
    host.frame("title", &[Node::button("start", "Start")])?;
    host.context.enqueue(Some("start"), Gesture::Click)?;
    let leak = session.assert_clean().unwrap_err();
    assert_eq!(leak.details["pendingRequestCount"], 1);
    let primary: Result<Json> = host.client.tree(&Wait::new(Duration::ZERO));
    let result = session.finish(primary).unwrap_err();
    assert_eq!(result.code, status::TIMEOUT);
    assert_eq!(result.details["teardown"]["code"], -2);
    assert_eq!(
        result.details["teardown"]["details"]["pendingRequestCount"],
        1
    );
    let clean = host.context.status()?;
    assert_eq!(clean["sessionEpoch"], 2);
    assert_eq!(clean["pendingRequestCount"], 0);
    Ok(())
}
