use gua_sdk::*;
use std::{cell::Cell, rc::Rc};

#[test]
fn transactional_frames_projection_and_queries() -> Result<()> {
    let rt = Runtime::new()?;
    rt.adapter_version("rust", env!("CARGO_PKG_VERSION"))?;
    let v = rt.version()?;
    assert_eq!(v["adapterVersions"]["rust"], env!("CARGO_PKG_VERSION"));
    assert_eq!(
        ensure_compatible(&v, &["raw_keyboard_input_v1"])
            .unwrap_err()
            .code,
        -2
    );
    let mut node = Node::button("start", "開始");
    node.bounds = [0., 1., 30., 40.];
    node.checked = Some(false);
    node.selected_index = Some(0);
    node.policy.allowed_actions = Some(&[]);
    let mut hidden = Node::text("admin", "private label");
    hidden.policy.private = true;
    rt.publish("title", &[node, hidden])?;
    let before = rt.tree()?;
    assert_eq!(before["nodes"].as_array().unwrap().len(), 2);
    assert_eq!(before["nodes"][0]["state"]["checked"], false);
    assert_eq!(before["nodes"][0]["state"]["selectedIndex"], 0);
    assert!(before["nodes"][0]["state"].get("focused").is_none());
    let force = [("state.focused", Field::Replace(Scalar::Bool(true)))];
    let mut a = Node::new("a", "textbox", "A");
    let mut b = Node::new("b", "textbox", "B");
    a.policy.rules = &force;
    b.policy.rules = &force;
    let error = rt
        .publish("two-player-focus", &[a, b])
        .expect_err("native end rejected the projected frame");
    assert_eq!(error.operation, "frame rejected");
    assert_eq!(rt.tree()?, before);
    assert!(
        rt.publish(
            "bad",
            &[Node::text("new", "first"), Node::text("bad", "a\0b")]
        )
        .is_err()
    );
    assert!(
        rt.publish("bad", &[Node::text("x", "x"), Node::text("x", "y")])
            .is_err()
    );
    assert!(
        rt.publish(
            "bad",
            &[Node {
                bounds: [0., f32::NAN, 1., 2.],
                ..Node::text("x", "x")
            }]
        )
        .is_err()
    );
    assert_eq!(rt.tree()?, before);
    assert_eq!(
        rt.query(&Selector {
            name: Some(Match::Contains("始")),
            ..Default::default()
        })?["matches"][0]["id"],
        "start"
    );
    rt.log(LogLevel::Info, "DEBUG-LOG")?;
    rt.set_profile(Profile::Player)?;
    assert!(rt.set_profile(Profile::Debug).is_err());
    let player = rt.tree()?;
    assert_eq!(player["nodes"].as_array().unwrap().len(), 1);
    assert!(!player.to_string().contains("private label"));
    assert_eq!(rt.status()?["nodeCount"], 1);
    assert!(!rt.diagnostics()?.to_string().contains("DEBUG-LOG"));
    assert!(!rt.logs()?.to_string().contains("DEBUG-LOG"));
    assert!(rt.enqueue(Some("start"), Gesture::Click).is_err());
    assert!(rt.request_screenshot(0).is_err());
    assert_eq!(rt.world_for(Profile::Debug).unwrap_err().code, -2);
    Ok(())
}

#[test]
fn explicit_world_exact_integers_and_player_proximity() -> Result<()> {
    let rt = Runtime::new()?;
    let mut origin = WorldObject::new("origin", "actor", [0.; 3]);
    let mut visible = WorldObject::new("door", "door", [3., 4., 0.]);
    let mut private = WorldObject::new("admin", "door", [1., 1., 1.]);
    origin.visible_to_player = true;
    visible.visible_to_player = true;
    visible.state.insert("open", false.into());
    private.visible_to_player = true;
    private.policy.private = true;
    rt.publish_world("arena", &[origin, visible, private])?;
    ensure_compatible(&rt.version()?, &["world_object_tree_v1"])?;
    let before = rt.world()?;
    assert_eq!(before["objects"].as_array().unwrap().len(), 3);
    let selector = WorldSelector {
        near: Some(("origin", 5.)),
        state: Some(("open", false.into())),
        ..Default::default()
    };
    let matches = rt.query_world(&selector, Profile::Player)?;
    assert_eq!(matches["matches"].as_array().unwrap().len(), 1);
    assert_eq!(matches["matches"][0]["id"], "door");
    assert_eq!(
        matches["spatial"]["distances"],
        json!([{"objectId":"door","distance":5}])
    );
    assert_eq!(
        rt.query_world(
            &WorldSelector {
                near: Some(("admin", 10.)),
                ..Default::default()
            },
            Profile::Player
        )?["matches"],
        json!([])
    );
    let mut invalid = WorldObject::new("bad", "item", [0.; 3]);
    invalid
        .state
        .insert("n", Scalar::Unsigned(9_007_199_254_740_993));
    assert!(rt.publish_world("bad", &[invalid]).is_err());
    assert!(
        rt.publish_world(
            "bad",
            &[
                WorldObject::new("x", "item", [0.; 3]),
                WorldObject::new("x", "item", [0.; 3])
            ]
        )
        .is_err()
    );
    assert_eq!(rt.world()?, before);
    rt.publish_world("arena", &[])?;
    assert_eq!(rt.world()?["objects"], json!([]));
    Ok(())
}

#[test]
fn request_specific_events_strict_reset_and_redaction() -> Result<()> {
    let ctx = Context::new()?;
    ctx.publish(
        "title",
        &[
            Node::new("login", "textbox", "Login"),
            Node::button("ok", "OK"),
        ],
    )?;
    let receipt = ctx.enqueue(
        Some("login"),
        Gesture::SetValue {
            value: "sensitive-secret",
            sensitive: true,
        },
    )?;
    assert_eq!(receipt, 1);
    let dirty = ctx.reset(Reset::default()).unwrap_err();
    assert_eq!(dirty.code, -2);
    assert_eq!(dirty.details["pendingRequestCount"], 1);
    assert_eq!(ctx.status()?["sessionEpoch"], 1);
    assert!(!ctx.diagnostics()?.to_string().contains("sensitive-secret"));
    ctx.emit_observed(Action::Click, "ok", "", false)?;
    assert!(ctx.poll(Some(receipt))?.is_none());
    let req = ctx.consume(Action::SetValue, Some("login"))?.unwrap();
    assert_eq!(req.id(), receipt);
    assert_eq!(req.value, "sensitive-secret");
    assert!(req.sensitive());
    assert_eq!(ctx.cancel(receipt), Cancellation::InFlight);
    req.succeed("sensitive-secret")?;
    let e = ctx.poll(Some(receipt))?.unwrap();
    assert!(e.succeeded && e.sensitive && e.value.is_empty());
    assert_eq!((e.request_id, e.session_epoch, e.revision), (receipt, 1, 1));
    assert_eq!(ctx.poll(None)?.unwrap().request_id, 0);
    assert!(!ctx.diagnostics()?.to_string().contains("sensitive-secret"));
    let abandoned = ctx.enqueue(Some("ok"), Gesture::Click)?;
    drop(ctx.consume(Action::Click, Some("ok"))?.unwrap());
    let event = ctx.poll(Some(abandoned))?.unwrap();
    assert!(!event.succeeded && event.error == -8);
    let cancelled = ctx.enqueue(Some("ok"), Gesture::Click)?;
    assert_eq!(ctx.cancel(cancelled), Cancellation::Cancelled);
    assert!(ctx.consume(Action::Click, Some("ok"))?.is_none());
    assert_eq!(ctx.reset(Reset::default())?["sessionEpoch"], 2);
    assert_eq!(
        ctx.reset(Reset {
            expected_epoch: 1,
            ..Default::default()
        })
        .unwrap_err()
        .code,
        -3
    );
    Ok(())
}

#[test]
fn screenshots_are_one_shot_and_epoch_scoped() -> Result<()> {
    let rt = Runtime::new()?;
    let id = rt.request_screenshot(0)?;
    assert!(rt.consume_screenshot().is_none());
    rt.publish("s", &[])?;
    let pending = rt.consume_screenshot().unwrap();
    assert_eq!(pending.request_id, id);
    pending.complete(Screenshot::Headless)?;
    let result = rt.poll_screenshot(id)?.unwrap();
    assert_eq!(result["requestId"], id);
    assert_eq!(result["unavailable"], "headless");
    assert!(rt.poll_screenshot(id)?.is_none());
    let next = rt.request_screenshot(1)?;
    rt.reset(Reset::default())?;
    assert_eq!(
        rt.poll_screenshot(next)?.unwrap()["unavailable"],
        "stale_session"
    );
    Ok(())
}

#[test]
fn virtual_clock_acknowledged_only_by_a_published_frame() -> Result<()> {
    let calls = Cell::new(0);
    let rt = Runtime::new()?;
    rt.enable_clock(true);
    ensure_compatible(&rt.version()?, &["virtual_clock_v1"])?;
    let mut clock = rt.clock();
    clock.schedule(10., Some(10.), || calls.set(calls.get() + 1))?;
    clock.install(100., 10.)?;
    clock.pause()?;
    clock.run_for(25., None)?;
    let mut ticks = vec![];
    assert_eq!(clock.drain(|s| ticks.push(s.delta_ms))?, 3);
    assert_eq!(ticks, [10., 10., 5.]);
    assert_eq!(calls.get(), 2);
    assert_eq!(clock.status()?["completedOperationSequence"], 0);
    rt.publish("tick", &[])?;
    assert_eq!(clock.status()?["completedOperationSequence"], 1);
    rt.reset(Reset::default())?;
    clock.install(100., 10.)?;
    clock.advance(20.)?;
    clock.drain(|_| {})?;
    assert_eq!(calls.get(), 2);
    Ok(())
}

#[test]
fn input_grants_confirmation_revocation_and_owner_cleanup() -> Result<()> {
    let shutdown = Rc::new(Cell::new(false));
    let mut rt = Runtime::new()?;
    let grants = Inputs {
        semantic: true,
        keyboard: true,
        ..Default::default()
    };
    let sentinel = shutdown.clone();
    rt.enable_inputs(grants, move || sentinel.set(true))?;
    let mut action = GameAction::new("jump", ValueType::Button);
    action.requires_confirmation = true;
    action.tags = &["locomotion"];
    rt.publish_actions("game", &[action])?;
    assert_eq!(
        rt.find_actions(
            &ActionSelector {
                tags: &["locomotion"],
                ..Default::default()
            },
            Profile::Debug
        )?["count"],
        1
    );
    let player = rt.input_session(Profile::Player)?;
    let mut input = Input::new(InputKind::Semantic, Operation::Press, "jump");
    assert_eq!(player.send(&input, None).unwrap_err().code, -4);
    rt.allow_player_inputs(grants);
    assert_eq!(player.send(&input, None).unwrap_err().code, -7);
    input.confirmed = true;
    let id = player.send(&input, None)?;
    rt.allow_player_inputs(Inputs::default());
    assert!(rt.consume_input()?.is_none());
    let denied = player.poll(id)?.unwrap();
    assert_eq!(denied["succeeded"], false);
    assert_eq!(denied["errorCode"], -4);
    drop(player);
    while let Some(req) = rt.consume_input()? {
        req.succeed()?;
    }
    let session = rt.input_session(Profile::Debug)?;
    let mut key = Input::new(InputKind::Keyboard, Operation::Down, "Space");
    key.value = json!(true);
    key.lease_ms = 100;
    let id = session.send(&key, None)?;
    let hold = rt.consume_input()?.unwrap();
    assert_eq!((hold.id(), hold.owner), (id, session.owner()));
    assert!(session.poll(id)?.is_none());
    hold.succeed()?;
    assert_eq!(session.poll(id)?.unwrap()["succeeded"], true);
    assert!(session.poll(id)?.is_none());
    assert_eq!(rt.tick_leases(1.)?, 0);
    assert_eq!(rt.tick_leases(100.)?, 1);
    assert_eq!(rt.tick_leases(1.)?, 0);
    assert!(rt.tick_leases(f64::NAN).is_err());
    let expired = rt.consume_input()?.unwrap();
    assert_eq!(
        (expired.owner, expired.operation),
        (session.owner(), Operation::Release)
    );
    expired.succeed()?;
    let owner = session.owner();
    session.send(&key, None)?;
    let late = rt.consume_input()?.unwrap();
    drop(session);
    let cleanup = rt.consume_input()?.unwrap();
    assert_eq!(
        (cleanup.owner, cleanup.operation),
        (owner, Operation::ReleaseAll)
    );
    cleanup.succeed()?;
    late.succeed()?;
    let final_cleanup = rt.consume_input()?.unwrap();
    assert_eq!(
        (final_cleanup.owner, final_cleanup.operation),
        (owner, Operation::ReleaseAll)
    );
    final_cleanup.succeed()?;
    assert!(rt.consume_input()?.is_none());
    drop(rt);
    assert!(shutdown.get());
    Ok(())
}
