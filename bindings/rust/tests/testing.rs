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
fn accepted_receipts_wait_for_their_own_host_completion_and_epoch() -> Result<()> {
    use gua_sdk::Profile;
    let rt = Runtime::new()?;
    rt.publish("two", &[Node::button("a", "A"), Node::button("b", "B")])?;
    let port = std::net::TcpListener::bind("127.0.0.1:0")?
        .local_addr()?
        .port();
    rt.start_bridge(port)?;
    let mut client = Client::loopback(port)?;
    let wait = Wait::new(Duration::from_secs(3));
    let a = Locator::id("a");
    let b = Locator::id("b");
    rt.emit_observed(Action::Click, "a", "", false)?;
    rt.emit_observed(Action::SetValue, "b", "private-queue", true)?;
    let mut first = a.enqueue(&client, Gesture::Click, &wait)?;
    let second = b.enqueue(&client, Gesture::Click, &wait)?;
    assert_eq!(
        (
            first.request_id(),
            second.request_id(),
            first.session_epoch()
        ),
        (1, 2, 1)
    );
    assert!(first.poll(&wait)?.is_none());
    let pending = rt.consume(Action::Click, Some("a"))?.unwrap();
    let next = rt.consume(Action::Click, Some("b"))?.unwrap();
    assert_eq!((pending.id(), next.id()), (1, 2));
    next.fail(-4)?;
    assert!(first.poll(&wait)?.is_none());
    let failed = second.wait(&wait).unwrap_err();
    assert_eq!((failed.code, failed.request_id), (status::FAILED, 2));
    assert_eq!(failed.details["hostConfirmed"], true);
    assert_eq!(failed.details["succeeded"], false);
    assert_eq!(failed.details["hostError"], -4);
    pending.succeed("")?;
    let completed = first.poll(&wait)?.unwrap();
    assert_eq!(completed.request_id(), 1);
    assert_eq!(completed.details()["hostConfirmed"], true);
    let mut recording = Recording::default();
    recording.append(&completed, Duration::ZERO, None, None)?;
    assert_eq!(recording.document()["steps"].as_array().unwrap().len(), 1);
    assert_eq!(recording.document()["steps"][0]["target"]["id"], "a");
    assert_eq!(first.poll(&wait).unwrap_err().code, status::INVALID);
    drop(first);
    let seen = client.next_event(&wait)?.unwrap();
    assert_eq!(
        (
            seen.action,
            seen.node.as_str(),
            seen.request_id,
            seen.session_epoch
        ),
        (Action::Click, "a", 0, 1)
    );
    let private = client.next_event(&wait)?.unwrap();
    assert!(private.sensitive && private.value.is_empty());
    assert!(!format!("{private:?}").contains("private-queue"));
    assert!(client.next_event(&wait)?.is_none());
    let guard = DispatchGuard::ui(&client.observe(&wait)?, Profile::Debug)?;
    let mut guarded = b.enqueue_guarded(&client, Gesture::Click, &guard, &wait)?;
    assert_eq!(guarded.request_id(), 3);
    assert!(guarded.poll(&wait)?.is_none());
    rt.consume(Action::Click, Some("b"))?.unwrap().succeed("")?;
    assert_eq!(guarded.wait(&wait)?.request_id(), 3);
    let mut stale = a.enqueue(&client, Gesture::Click, &wait)?;
    rt.reset(Reset {
        strict: false,
        ..Reset::default()
    })?;
    let error = stale.poll(&wait).unwrap_err();
    assert_eq!((error.request_id, error.code), (4, status::UNCONFIRMED));
    assert_eq!(error.details["stage"], "completion");
    assert_eq!(error.details["hostConfirmed"], false);
    assert_eq!(error.details["sideEffectsUnknown"], true);
    Ok(())
}

#[test]
fn abandoned_or_cancelled_receipts_never_consume_another_result() -> Result<()> {
    let host = TestHost::new()?;
    host.frame("login", &[Node::new("login", "textbox", "Login")])?;
    let wait = Wait::default();
    let input = Locator::id("login");
    let gesture = Gesture::SetValue {
        value: "private-receipt",
        sensitive: true,
    };
    let first = input.enqueue(&host.client, gesture, &wait)?;
    let id = first.request_id();
    drop(first);
    let second = input.enqueue(&host.client, gesture, &wait)?;
    let token = CancelToken::new()?;
    token.cancel();
    let error = second.wait(&wait.clone().cancelling(&token)).unwrap_err();
    assert_eq!((error.code, error.request_id), (status::CANCELLED, 2));
    assert_eq!(error.details["sideEffectsUnknown"], true);
    assert!(!error.details.to_string().contains("private-receipt"));
    let third = input.enqueue(&host.client, gesture, &wait)?;
    for expected in [id, 2, 3] {
        let op = host
            .context
            .consume(Action::SetValue, Some("login"))?
            .unwrap();
        assert_eq!(op.id(), expected);
        op.succeed("private-receipt")?;
    }
    let completed = third.wait(&wait)?;
    assert_eq!(completed.request_id(), 3);
    assert_eq!(completed.details()["value"], "");
    assert_eq!(completed.details()["sensitive"], true);
    let mut recording = Recording::default();
    recording.append(&completed, Duration::ZERO, Some("login-secret"), None)?;
    assert_eq!(
        recording.document()["steps"][0]["secretKey"],
        "login-secret"
    );
    assert!(!recording.document().to_string().contains("private-receipt"));
    for expected in [id, 2] {
        assert_eq!(
            host.context.poll(Some(expected))?.unwrap().request_id,
            expected
        );
    }
    assert!(host.context.poll(None)?.is_none());
    Ok(())
}

#[test]
fn input_receipt_preserves_redaction_and_abandonment_disconnects_the_owner() -> Result<()> {
    use gua_sdk::{Input, InputKind, Inputs, Operation};
    let mut rt = Runtime::new()?;
    let permissions = Inputs {
        keyboard: true,
        text: true,
        ..Inputs::default()
    };
    rt.enable_inputs(permissions, || {})?;
    rt.publish("live", &[])?;
    let port = std::net::TcpListener::bind("127.0.0.1:0")?
        .local_addr()?
        .port();
    rt.start_bridge(port)?;
    let client = Client::loopback(port)?;
    let wait = Wait::new(Duration::from_secs(3));
    let mut text = Input::new(InputKind::Text, Operation::Set, "");
    text.value = json!("receipt-secret");
    text.sensitive = true;
    let mut receipt = client.enqueue_input(&text, permissions, None, &wait)?;
    assert_eq!((receipt.request_id(), receipt.session_epoch()), (1, 1));
    assert!(receipt.poll(&wait)?.is_none());
    assert_eq!(
        client.input_state(&wait).unwrap_err().operation,
        "busy client"
    );
    let received = rt.consume_input()?.unwrap();
    let owner = received.owner;
    assert_eq!(received.id(), 1);
    assert_eq!(received.value, json!("receipt-secret"));
    received.succeed()?;
    let completed = receipt.poll(&wait)?.unwrap();
    assert_eq!(receipt.poll(&wait).unwrap_err().code, status::INVALID);
    assert_eq!(completed.request_id(), 1);
    assert_eq!(completed.details()["hostConfirmed"], true);
    assert!(!completed.details().to_string().contains("receipt-secret"));
    let mut recording = Recording::default();
    recording.append(&completed, Duration::ZERO, Some("text-secret"), None)?;
    assert_eq!(recording.document()["schemaVersion"], 2);
    assert_eq!(recording.document()["steps"][0]["secretKey"], "text-secret");
    assert!(!recording.document().to_string().contains("receipt-secret"));
    let key = Input::new(InputKind::Keyboard, Operation::Down, "Space");
    let hold = client.enqueue_input(&key, permissions, None, &wait)?;
    assert_eq!(hold.request_id(), 2);
    let pressed = rt.consume_input()?.unwrap();
    assert_eq!(pressed.owner, owner);
    pressed.succeed()?;
    drop(hold);
    let start = Instant::now();
    let cleanup = loop {
        if let Some(request) = rt.consume_input()? {
            break request;
        }
        assert!(
            start.elapsed() < wait.timeout,
            "host did not receive cleanup"
        );
        thread::sleep(Duration::from_millis(2));
    };
    assert_eq!(
        (cleanup.owner, cleanup.operation),
        (owner, Operation::ReleaseAll)
    );
    cleanup.succeed()?;
    assert!(rt.consume_input()?.is_none());
    assert_eq!(client.tree(&wait).unwrap_err().code, status::DISCONNECTED);
    Ok(())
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
