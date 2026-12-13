use gua_sdk::{
    Action, ActionSelector, Gesture, Input, InputKind, Inputs, Json, Operation, Profile, Reset,
    Result, json, testing::*,
};
use std::{fs, path::Path, thread, time::Duration};
mod artifacts;
mod execution_probe;
mod unity_probe;

fn main() -> Result<()> {
    let args: Vec<_> = std::env::args().collect();
    if args[1] == "--tls-listener" {
        use std::net::{Ipv4Addr, SocketAddr, TcpListener};
        let port = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?
            .local_addr()?
            .port();
        let root = Path::new(&args[2]);
        let cert = root.join("localhost.pem");
        let private = root.join("localhost.key");
        let key = std::env::var("GUA_SAMPLE_NETWORK_KEY").unwrap();
        let game = gua_sdk::Runtime::new()?;
        game.publish("secure", &[])?;
        let start = game.start_network(
            Ipv4Addr::LOCALHOST,
            port,
            &key,
            Some((cert.to_str().unwrap(), private.to_str().unwrap())),
        );
        if args[3] == "disabled" {
            assert!(start.is_err(), "listener did not reject unavailable TLS");
            assert!(!game.bridge_running());
            println!("Disabled native TLS refused to start the listener");
            return Ok(());
        }
        assert_eq!(args[3], "enabled");
        start?;
        let ca = fs::read(root.join("ca.pem"))?;
        let wait = Wait::new(Duration::from_secs(5));
        let address = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
        let connect = |name| {
            Client::network(
                address,
                &key,
                NetworkSecurity::Tls {
                    server_name: name,
                    ca_pem: Some(&ca),
                },
                &wait,
            )
        };
        assert!(matches!(connect("127.0.0.1"),Err(e) if e.code==status::DISCONNECTED));
        let verified = connect("localhost")?;
        assert_eq!(verified.tree(&wait)?["screen"], "secure");
        println!("Authenticated Rust client read the Rust Runtime over native TLS");
        return Ok(());
    }
    if matches!(args[1].as_str(), "--godot" | "--unity") {
        let wait = Wait::new(Duration::from_secs(15));
        let client =
            execution::Deadline::new(&wait)?.connect_loopback(args[2].parse().unwrap(), &[])?;
        if args[1] == "--unity" {
            return unity_probe::run(&client, &wait);
        }
        client.wait_for_ui(&wait, |ui| ui["screen"] == "title")?;
        let start = Locator::id("start");
        let receipt = start.click(&client, &wait)?;
        assert_ne!(receipt.request_id(), 0);
        assert_eq!(receipt.details()["requestId"], receipt.request_id());
        assert_eq!(receipt.details()["hostConfirmed"], true);
        client.wait_for_ui(&wait, |ui| ui["screen"] == "loading")?;
        start.wait_for_hidden(&client, &wait)?;
        Locator::id("loading")
            .visible(true)
            .wait_for_count(&client, 1, &wait)?;
        println!(
            "Godot confirmed request {}: title -> loading",
            receipt.request_id()
        );
        return Ok(());
    }
    if args[1] == "--launch" {
        return execution_probe::run(Path::new(&args[2]), &args[3], Path::new(&args[4]));
    }
    if matches!(args[1].as_str(), "--produce" | "--consume") {
        return artifacts::exchange(Path::new(&args[2]), args[1] == "--consume");
    }
    let mode = args[2].as_str();
    let mut wait = Wait::new(Duration::from_secs(3));
    wait.interval = Duration::from_millis(5);
    if mode.starts_with("tls-") {
        let endpoint = format!("127.0.0.1:{}", args[1]).parse().unwrap();
        let key = std::env::var("GUA_SAMPLE_NETWORK_KEY").unwrap();
        let ca = fs::read(&args[3])?;
        let tls = NetworkSecurity::Tls {
            server_name: if mode == "tls-wrong-name" {
                "other.example"
            } else {
                "localhost"
            },
            ca_pem: (mode != "tls-untrusted").then_some(ca.as_slice()),
        };
        if mode == "tls-cancel" {
            let stop = CancelToken::new()?;
            wait = wait.cancelling(&stop);
            thread::spawn(move || {
                thread::sleep(Duration::from_millis(500));
                stop.cancel()
            });
        }
        let connection = Client::network(endpoint, &key, tls, &wait);
        if mode == "tls-input-epoch" {
            let client = connection?;
            let key = Input::new(InputKind::Keyboard, Operation::Down, "Space");
            let allowed = Inputs {
                keyboard: true,
                ..Inputs::default()
            };
            let receipt = client.enqueue_input(&key, allowed, None, &wait)?;
            assert_eq!((receipt.request_id(), receipt.session_epoch()), (1, 1));
            let error = receipt.wait(&wait).unwrap_err();
            assert_eq!((error.code, error.request_id), (status::UNCONFIRMED, 1));
            assert_eq!(error.details["stage"], "input-completion");
            assert_eq!(error.details["error"], "stale_session");
            assert_eq!(error.details["hostConfirmed"], false);
            assert_eq!(error.details["sideEffectsUnknown"], true);
            assert_eq!(client.status(&wait).unwrap_err().code, status::DISCONNECTED);
            return Ok(());
        }
        if mode.starts_with("tls-subscribe") || mode.starts_with("tls-poll") {
            let subscription = connection?.subscribe(&wait);
            if mode.starts_with("tls-subscribe") {
                assert!(
                    matches!(subscription,Err(e) if e.code==status::UNCONFIRMED),
                    "invalid subscription accepted"
                );
            } else {
                let mut subscription = subscription?;
                if mode == "tls-poll-sticky" {
                    let gap = subscription.poll(&wait)?;
                    assert_eq!(gap["document"]["status"], "gap");
                    assert_eq!(gap["document"]["events"], json!([]));
                }
                let error = subscription.poll(&wait).unwrap_err();
                if mode == "tls-poll-reject" {
                    assert_eq!(error.code, status::REJECTED);
                    assert_eq!(subscription.poll(&wait)?["document"]["status"], "ok");
                    subscription.close(&wait)?;
                } else {
                    assert_eq!(error.code, status::UNCONFIRMED);
                    assert_eq!(
                        subscription.poll(&wait).unwrap_err().code,
                        status::DISCONNECTED
                    );
                }
            }
            return Ok(());
        }
        if mode == "tls-ok" {
            assert_eq!(connection?.logs(&wait)?, json!([]));
        } else {
            let Err(e) = connection else {
                panic!("invalid peer accepted")
            };
            let expected = match mode {
                "tls-bad-ack" | "tls-duplicate" => status::UNCONFIRMED,
                "tls-cancel" => status::CANCELLED,
                "tls-wrong-name" | "tls-untrusted" => status::DISCONNECTED,
                _ => panic!("unexpected TLS case"),
            };
            assert_eq!(e.code, expected, "{e:?}");
            assert!(!format!("{e:?} {}", e.details).contains(&key));
        }
        return Ok(());
    }
    if mode == "network" {
        let endpoint = format!("127.0.0.1:{}", args[1]).parse().unwrap();
        let key = std::env::var("GUA_SAMPLE_NETWORK_KEY").unwrap();
        let bad_key = if key.starts_with('0') {
            "1".repeat(64)
        } else {
            "0".repeat(64)
        };
        let Err(e) = Client::network(
            endpoint,
            &bad_key,
            NetworkSecurity::TrustedIsolatedLan,
            &wait,
        ) else {
            panic!("bad key accepted");
        };
        assert_eq!(e.code, status::DISCONNECTED);
        assert!(!format!("{e:?}").contains(&bad_key));
        let client = Client::network(endpoint, &key, NetworkSecurity::TrustedIsolatedLan, &wait)?;
        return probe(client, &wait, None);
    }
    let client = Client::loopback(args[1].parse().unwrap())?;
    if mode == "rust-game" {
        return probe(client, &wait, Some(args[1].parse().unwrap()));
    }
    if mode.starts_with("input-") {
        return input(&client, mode, &fs::read_to_string(&args[3])?, wait);
    }
    let start = Locator::id("start");
    start.wait_for_actionable(&client, Action::Click, &wait)?;
    if mode == "duplicate" {
        let first = start.click(&client, &wait)?;
        assert_eq!(first.request_id(), 72);
        assert_eq!(first.details()["hostConfirmed"], true);
    }
    if mode == "replay" {
        let recording = fs::read_to_string(&args[3])?;
        let action = client.replay(
            &recording,
            &json!({}),
            &json!({"login":"resolved-secret"}),
            &wait,
        )?;
        assert_eq!(action.request_id(), 2);
        let report = action.details();
        confirmed_steps(report, &[47, 48]);
        assert_eq!(report["steps"][0]["result"]["sensitive"], true);
        assert_eq!(report["steps"][0]["result"]["value"], "");
        assert!(!report.to_string().contains("resolved-secret"));
        Locator::id("ready").resolve(&client, &wait)?;
        println!("replayed and observed");
        return Ok(());
    }
    let expected = match mode {
        "success" => 0,
        "failure" => status::FAILED,
        "wrong" | "duplicate" | "reset" => status::UNCONFIRMED,
        "disconnect" => status::DISCONNECTED,
        "cancel" => status::CANCELLED,
        "late" | "missing" => {
            wait.timeout = Duration::from_millis(500);
            status::TIMEOUT
        }
        _ => panic!("unknown case"),
    };
    let result = if matches!(mode, "wrong" | "missing" | "failure") {
        let receipt = start.enqueue(&client, Gesture::Click, &wait)?;
        assert_eq!(receipt.request_id(), if mode == "wrong" { 72 } else { 1 });
        assert_eq!(receipt.session_epoch(), 1);
        receipt.wait(&wait)
    } else {
        let task = start.act_async(&client, Gesture::Click, &wait)?;
        if mode == "cancel" {
            thread::sleep(Duration::from_millis(350));
            task.cancel();
        }
        task.join()
    };
    let (code, id, details) = outcome(result);
    assert_eq!(code, expected, "{details}");
    assert_eq!(
        id,
        if matches!(mode, "wrong" | "duplicate") {
            72
        } else {
            1
        }
    );
    assert_eq!(details["requestId"], id);
    assert_eq!(
        details["stage"],
        if mode == "duplicate" {
            "enqueue"
        } else {
            "completion"
        }
    );
    assert_eq!(
        details["hostConfirmed"],
        matches!(mode, "success" | "failure")
    );
    match mode {
        "success" => {
            assert_eq!(details["succeeded"], true);
            assert_eq!(details["hostError"], 0);
            Locator::id("ready").visible(true).resolve(&client, &wait)?;
            start.wait_for_hidden(&client, &wait)?;
            assert_eq!(client.tree(&wait)?["screen"], "game");
        }
        "failure" => {
            assert_eq!(details["hostError"], -4);
            assert_eq!(details["succeeded"], false);
            start.resolve(&client, &wait)?;
        }
        _ => {
            assert_eq!(details["sideEffectsUnknown"], true);
            if mode == "wrong" {
                assert_eq!(details["error"], "invalid_completion");
            }
            if mode == "duplicate" {
                assert_eq!(details["error"], "invalid_receipt");
            }
        }
    }
    println!(
        "request {id} status {code} phase {} hostConfirmed {}",
        details["stage"], details["hostConfirmed"]
    );
    Ok(())
}

fn outcome(result: Result<Report>) -> (i32, u64, Json) {
    match result {
        Ok(r) => (0, r.request_id(), r.into_json()),
        Err(e) => (e.code, e.request_id, e.details),
    }
}

fn confirmed_steps(report: &Json, recorded: &[u64]) {
    assert_eq!(report["primaryStatus"], 0);
    assert_eq!(report["stepCount"], recorded.len());
    assert_eq!(report["completedSteps"], recorded.len());
    assert_eq!(report["steps"].as_array().unwrap().len(), recorded.len());
    for (i, &old) in recorded.iter().enumerate() {
        let step = &report["steps"][i];
        assert_eq!(step["index"], i);
        assert_eq!(step["recordedRequestId"], old);
        assert_eq!(step["status"], 0);
        assert_eq!(step["result"]["requestId"], i + 1);
        assert_eq!(step["result"]["hostConfirmed"], true);
        assert_eq!(step["result"]["succeeded"], true);
    }
}

fn input(client: &Client, mode: &str, recording: &str, wait: Wait) -> Result<()> {
    let denied = client
        .replay(recording, &json!({}), &json!({}), &wait)
        .unwrap_err();
    assert_eq!((denied.code, denied.request_id), (status::UNSUPPORTED, 0));
    assert_eq!(denied.details["error"], "game_input_not_enabled");
    let options = json!({"allowGameInput":true});
    if mode == "input-mcp" {
        let secrets = json!({"chat-secret":"resolved-secret"});
        let denied = client
            .replay(recording, &options, &secrets, &wait)
            .unwrap_err();
        assert_eq!((denied.code, denied.request_id), (status::REJECTED, 0));
        assert_eq!(
            denied.details["steps"][0]["result"]["error"],
            "confirmation_required"
        );
        let action = client.replay(
            recording,
            &json!({"allowGameInput":true,"confirmedActionIds":["chat"]}),
            &secrets,
            &wait,
        )?;
        assert_eq!(action.request_id(), 3);
        let data = action.details();
        confirmed_steps(data, &[12, 13, 14]);
        assert_eq!(data["cleanupStatus"], 0);
        assert_eq!(data["cleanup"]["requestId"], 4);
        assert_eq!(data["cleanup"]["hostConfirmed"], true);
        assert!(!data.to_string().contains("resolved-secret"));
        return Ok(());
    }
    let task = client.replay_async(recording.to_string(), options, json!({}), &wait)?;
    if mode.ends_with("-cancel") {
        thread::sleep(Duration::from_millis(500));
        task.cancel();
    }
    let (code, _, r) = outcome(task.join());
    let expected = match mode {
        "input-success" => 0,
        "input-failure" => status::FAILED,
        "input-disconnect" => status::DISCONNECTED,
        "input-duplicate" => status::UNCONFIRMED,
        "input-cancel" | "input-poll-cancel" => status::CANCELLED,
        _ => panic!("unknown input case"),
    };
    assert_eq!(code, expected, "{r}");
    assert_eq!(
        r["stepCount"],
        if mode == "input-duplicate" { 1 } else { 2 }
    );
    assert_eq!(
        r["completedSteps"],
        match mode {
            "input-success" => 2,
            "input-disconnect" => 0,
            _ => 1,
        }
    );
    assert_eq!(
        r["steps"].as_array().unwrap().len(),
        if matches!(mode, "input-disconnect" | "input-duplicate") {
            1
        } else {
            2
        }
    );
    let first = &r["steps"][0]["result"];
    assert_eq!(first["requestId"], 1);
    assert_eq!(first["hostConfirmed"], mode != "input-disconnect");
    let cleanup = &r["cleanup"];
    if mode == "input-duplicate" {
        assert_eq!(r["primaryStatus"], 0);
        assert_eq!(r["cleanupStatus"], status::UNCONFIRMED);
        assert_eq!(cleanup["stage"], "cleanup-enqueue");
        assert_eq!(cleanup["error"], "invalid_receipt");
        assert_eq!(cleanup["hostConfirmed"], false);
        assert_eq!(cleanup["sideEffectsUnknown"], true);
    } else if mode == "input-disconnect"
        || (mode == "input-poll-cancel" && r["cleanupStatus"] == status::DISCONNECTED)
    {
        if mode == "input-disconnect" {
            assert_eq!(first["sideEffectsUnknown"], true);
        }
        assert_eq!(r["cleanupStatus"], status::DISCONNECTED);
        assert_eq!(cleanup["hostConfirmed"], false);
        assert_eq!(cleanup["error"], "disconnected");
    } else {
        assert_eq!(r["cleanupStatus"], 0);
        assert_eq!(cleanup["requestId"], 2);
        assert_eq!(cleanup["hostConfirmed"], true);
        assert_eq!(cleanup["succeeded"], true);
    }
    if mode == "input-success" {
        Locator::id("ready").resolve(client, &wait)?;
    }
    println!(
        "completed {} cleanup {}",
        r["completedSteps"], r["cleanupStatus"]
    );
    Ok(())
}

fn probe(client: Client, wait: &Wait, other_port: Option<u16>) -> Result<()> {
    let version = client.version(
        &[
            "virtual_clock_v1",
            "observe_v1",
            "raw_keyboard_input_v1",
            "guarded_dispatch_v1",
        ],
        wait,
    )?;
    assert_eq!(version["adapterVersions"]["rust"], version["coreVersion"]);
    assert_eq!(
        client
            .version(&["raw_pointer_input_v1"], wait)
            .unwrap_err()
            .code,
        status::UNSUPPORTED
    );
    assert_eq!(
        client
            .bridge(json!({"type":"click_node","nodeId":"start"}), wait)
            .unwrap_err()
            .code,
        status::UNSUPPORTED
    );
    assert_eq!(client.status(wait)?["pendingRequestCount"], 0);
    let unavailable = client.capture(0, wait).unwrap_err();
    assert_eq!(unavailable.details["error"], "headless");
    assert!(client.observe(wait)?.is_object());
    let mut sub = client.subscribe(wait)?;
    assert!(sub.initial.is_object());
    assert!(sub.poll(wait)?.is_object());
    let client = sub.close(wait)?;
    assert!(client.lint(true, wait)?.is_object());
    client.clock(
        ClockCommand::Install {
            initial: Duration::ZERO,
            step: Some(Duration::from_millis(10)),
        },
        wait,
    )?;
    client.clock(ClockCommand::Pause, wait)?;
    let receipt = client.clock(
        ClockCommand::RunFor {
            duration: Duration::from_millis(25),
            step: None,
        },
        wait,
    )?;
    assert_eq!(receipt["operationSequence"], 1);
    assert_eq!(receipt["completedOperationSequence"], 1);
    assert!(
        client.status(wait)?["frameSequence"].as_u64().unwrap()
            > receipt["completionAfterFrameSequence"].as_u64().unwrap()
    );
    client.clock(ClockCommand::Resume, wait)?;
    let observation = client.observe(wait)?;
    let tree = client.tree(wait)?;
    let guard = DispatchGuard::observed(&observation, &tree, Profile::Debug)?;
    assert!(
        matches!(DispatchGuard::observed(&observation,&tree,Profile::Player),Err(e) if e.code==status::REJECTED)
    );
    let start = Locator::id("start");
    let mut observed_elsewhere = observation.clone();
    observed_elsewhere["document"]["sourceId"] = "different-host".into();
    let wrong = DispatchGuard::ui(&observed_elsewhere, Profile::Debug)?;
    let err = start
        .guarded(&client, Gesture::Click, &wrong, wait)
        .unwrap_err();
    assert_eq!((err.code, err.request_id), (status::REJECTED, 0));
    assert_eq!(err.details["error"], "source_mismatch");
    let mut changed = observation.clone();
    changed["document"]["uiRevision"] = (tree["revision"].as_u64().unwrap() + 1).into();
    assert!(DispatchGuard::observed(&changed, &tree, Profile::Debug).is_err());
    let stale = DispatchGuard::ui(&changed, Profile::Debug)?;
    let err = start
        .guarded(&client, Gesture::Click, &stale, wait)
        .unwrap_err();
    assert_eq!((err.code, err.request_id), (status::REJECTED, 0));
    assert_eq!(err.details["hostError"], -7);
    assert_eq!(client.status(wait)?["pendingRequestCount"], 0);
    let action = start.guarded(&client, Gesture::Click, &guard, wait)?;
    assert_eq!(action.request_id(), 1);
    assert_eq!(action.details()["hostConfirmed"], true);
    client.wait_for_ui(wait, |ui| {
        ui["screen"] == "game" && ui["nodes"][0]["id"] == "ready"
    })?;
    client.wait_for_world(wait, |world| {
        world["objects"].as_array().is_some_and(|a| {
            a.len() == 1 && a[0]["id"] == "hero" && a[0]["state"]["playing"] == true
        })
    })?;
    let status = client.status(wait)?;
    assert_eq!(status["sessionEpoch"], 1);
    let (actions, input_guard) =
        client.guarded_inputs(&observation, Profile::Debug, false, wait)?;
    assert_eq!(actions["actions"].as_array().unwrap().len(), 1);
    assert!(
        start
            .guarded(&client, Gesture::Click, &input_guard, wait)
            .is_err()
    );
    let map = client.find_inputs(
        &ActionSelector {
            id: Some("jump"),
            ..Default::default()
        },
        false,
        wait,
    )?;
    assert_eq!(map["count"], 1);
    let permissions = Inputs {
        semantic: true,
        keyboard: true,
        ..Default::default()
    };
    let mut jump = Input::new(InputKind::Semantic, Operation::Press, "jump");
    assert!(input_command(&jump, permissions, Some(&guard)).is_err());
    let denied = client
        .send_input(&jump, permissions, Some(&input_guard), wait)
        .unwrap_err();
    assert_eq!((denied.code, denied.request_id), (status::REJECTED, 0));
    assert_eq!(denied.details["error"], "confirmation_required");
    jump.confirmed = true;
    let accepted = client.enqueue_input(&jump, permissions, Some(&input_guard), wait)?;
    assert_eq!((accepted.request_id(), accepted.session_epoch()), (1, 1));
    let jump = accepted.wait(wait)?;
    assert_eq!(jump.request_id(), 1);
    assert_eq!(jump.details()["hostConfirmed"], true);
    let key = Input::new(InputKind::Keyboard, Operation::Down, "Space");
    let denied = client
        .send_input(&key, Inputs::default(), Some(&input_guard), wait)
        .unwrap_err();
    assert_eq!((denied.code, denied.request_id), (status::UNSUPPORTED, 0));
    let key = client.send_input(&key, permissions, Some(&input_guard), wait)?;
    assert_eq!(key.request_id(), 2);
    client.wait_for_world(wait, |world| {
        world["objects"][0]["state"]["held"] == true
            && world["objects"][0]["state"]["jumped"] == true
    })?;
    let other = other_port.map(Client::loopback).transpose()?;
    if let Some(b) = &other {
        let release = b.release_inputs(wait)?;
        assert_eq!(release.request_id(), 3);
        assert_eq!(release.details()["hostConfirmed"], true);
        assert_eq!(b.input_state(wait)?["held"], json!([]));
        let owner = client.input_state(wait)?;
        assert_eq!(owner["held"].as_array().unwrap().len(), 1);
        assert_eq!(owner["held"][0]["target"], "Space");
        let frame = client.world(wait)?["frameSequence"].as_u64().unwrap();
        let current = client.wait_for_world(wait, |world| {
            world["frameSequence"].as_u64().unwrap() > frame
        })?;
        assert_eq!(
            current["objects"][0]["state"]["held"], true,
            "B released A's key"
        );
    }
    let release = client.release_inputs(wait)?;
    assert_eq!(release.request_id(), if other.is_some() { 4 } else { 3 });
    assert_eq!(release.details()["hostConfirmed"], true);
    let mut capture = Recording::default();
    for (n, step) in [&jump, &key, &release].into_iter().enumerate() {
        capture.append(step, Duration::from_millis(n as u64), None, None)?;
    }
    let recorded = capture.document();
    assert_eq!(recorded["schemaVersion"], 2);
    assert_eq!(recorded["steps"].as_array().unwrap().len(), 3);
    assert_eq!(recorded["steps"][0]["requestId"], 1);
    assert_eq!(recorded["steps"][2]["operation"], "release_all_game_inputs");
    assert!(!recorded.to_string().contains("confirmed"));
    validate_recording(&recorded.to_string())?.into_json();
    client.wait_for_world(wait, |world| world["objects"][0]["state"]["held"] == false)?;
    let stale = client
        .reset(
            Reset {
                expected_epoch: 2,
                ..Reset::default()
            },
            wait,
        )
        .unwrap_err();
    assert_eq!(stale.code, -3);
    assert_eq!(client.status(wait)?["sessionEpoch"], 1);
    let reset = client.reset(
        Reset {
            expected_epoch: 1,
            ..Reset::default()
        },
        wait,
    )?;
    assert_eq!(reset["sessionEpoch"], 2);
    let later = client.wait_for_ui(wait, |ui| ui["sessionEpoch"] == 2 && ui["screen"] == "game")?;
    assert!(
        matches!(DispatchGuard::observed(&observation,&later,Profile::Debug),Err(e) if e.code==status::REJECTED)
    );
    assert!(
        matches!(client.guarded_inputs(&observation,Profile::Debug,false,wait),Err(e) if e.code==status::REJECTED)
    );
    assert_eq!(client.status(wait)?["pendingRequestCount"], 0);
    println!("CONFIRMED {}", action.request_id());
    Ok(())
}
