use super::*;
use std::{cell::Cell, rc::Rc};

#[test]
fn launch_waits_for_listener_and_reads_the_key_once() -> Result<()> {
    use std::net::{Ipv4Addr, TcpListener};
    let port = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?
        .local_addr()?
        .port();
    let device = RuntimeDevice {
        endpoint: format!("ws://localhost:{port}"),
        ..profile()
    };
    let early = Deadline::new(&Wait::new(Duration::from_millis(100)))?;
    let error = device
        .connect_runtime(|_| panic!("key before TCP"), None, &early, true)
        .err()
        .unwrap();
    assert_eq!(error.code, status::TIMEOUT);
    let (stop, done) = std::sync::mpsc::channel();
    let runtime = thread::spawn(move || -> Result<()> {
        thread::sleep(Duration::from_millis(75));
        let rt = crate::Runtime::new()?;
        rt.publish(
            "ready",
            &[crate::Node::text("playtest-build.fixture", "Build")],
        )?;
        rt.start_network(Ipv4Addr::LOCALHOST, port, &"b".repeat(64), None)?;
        let _ = done.recv_timeout(Duration::from_secs(10));
        Ok(())
    });
    let deadline = Deadline::new(&Wait::new(Duration::from_secs(5)))?;
    let calls = Cell::new(0);
    let client = device.connect_runtime(
        |name| {
            assert_eq!(name, "dev/gua");
            calls.set(calls.get() + 1);
            Ok(vec![b'b'; 64])
        },
        None,
        &deadline,
        true,
    )?;
    assert_eq!(calls.get(), 1);
    assert_eq!(client.tree(&deadline.remaining()?)?["screen"], "ready");
    drop(client);
    let _ = stop.send(());
    runtime.join().unwrap()
}

fn profile() -> RuntimeDevice {
    RuntimeDevice {
        device_id: Uuid::from_u128(58),
        endpoint: "ws://127.0.0.1:8765".into(),
        trusted_isolated_lan: true,
        expected_build: "fixture".into(),
        runtime_key_reference: "dev/gua".into(),
    }
}

fn fixture(root: &Path) -> Result<(ExecutionHost, Product)> {
    fs::create_dir(root.join("Test.app"))?;
    fs::write(root.join("Test.app/Game Player"), b"player")?;
    Ok((
        ExecutionHost {
            reservation_directory: root.join("reserved"),
            product_root: root.into(),
        },
        Product::new(
            "Test.app",
            "Test.app/Game Player",
            format!("{:x}", Sha256::digest(b"player")),
        ),
    ))
}

#[test]
fn cancelled_launch_still_recovers_and_terminates_only_the_owned_pid() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let (host, product) = fixture(tmp.path())?;
    let calls = Rc::new(Cell::new(0));
    let step = calls.clone();
    let token = CancelToken::new()?;
    let wait = Wait::new(Duration::from_secs(3)).cancelling(&token);
    let tool: Tool = Box::new(move |exe, args, deadline| {
        let n = step.get();
        step.set(n + 1);
        assert_eq!(exe, if n == 0 { CODESIGN } else { XCRUN });
        match n {
            0 => {
                assert_eq!(args[0], "--verify");
                assert_eq!(args[1], "--strict");
                assert_eq!(args[2], "-R");
                assert_eq!(
                    args[3],
                    r#"=identifier "org.example.game" and info[CFBundleIdentifier] = "org.example.game" and info[CFBundleExecutable] = "Game Player""#
                );
            }
            1 => assert_eq!(args[2], "install"),
            2 => {
                assert_eq!(args[7], "launch");
                assert_eq!(args[10], "org.example.game");
                token.cancel();
                deadline.remaining()?;
                fs::write(
                    &args[4],
                    br#"{"result":{"process":{"processIdentifier":123}}}"#,
                )?;
            }
            3 => {
                deadline.remaining()?;
                assert_eq!(args[5], "terminate");
                assert_eq!(args[7], OsString::from(profile().device_id.to_string()));
                assert_eq!(args[8], "--pid");
                assert_eq!(args[9], "123");
            }
            _ => panic!("repeated command"),
        }
        Ok(())
    });
    let result: Result<()> = host.run(
        |_| Ok(product),
        profile().device_id,
        StartMode::Launch,
        || {
            IosDevice::with_tool(
                profile(),
                "org.example.game",
                |_| panic!("key after cancel"),
                None,
                tool,
            )
        },
        &wait,
        |_, _, _| panic!("continued after cancellation"),
    );
    assert_eq!(result.unwrap_err().code, status::CANCELLED);
    assert_eq!(calls.get(), 4);
    assert_eq!(fs::read_dir(host.reservation_directory)?.count(), 0);
    Ok(())
}

#[test]
fn unconfirmed_launch_keeps_the_device_reserved_without_guessing_a_pid() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let (host, product) = fixture(tmp.path())?;
    let calls = Rc::new(Cell::new(0));
    let step = calls.clone();
    let tool: Tool = Box::new(move |_, args, _| {
        step.set(step.get() + 1);
        assert!(step.get() <= 3, "unowned termination");
        if step.get() == 3 {
            fs::write(
                &args[4],
                br#"{"result":{"process":{"processIdentifier":0}}}"#,
            )?;
        }
        Ok(())
    });
    let result: Result<()> = host.run(
        |_| Ok(product),
        profile().device_id,
        StartMode::Launch,
        || {
            IosDevice::with_tool(
                profile(),
                "org.example.game",
                |_| panic!("key without owner"),
                None,
                tool,
            )
        },
        &Wait::new(Duration::from_secs(3)),
        |_, _, _| panic!("continued without launch result"),
    );
    let err = result.unwrap_err();
    assert_eq!(err.operation, "iOS launch identity");
    assert_eq!(err.code, status::UNCONFIRMED);
    assert_eq!(err.details["cleanupError"], status::UNCONFIRMED);
    assert_eq!(err.details["reservationRetained"], true);
    assert_eq!(calls.get(), 3);
    assert_eq!(fs::read_dir(host.reservation_directory)?.count(), 1);
    Ok(())
}

#[test]
fn device_profile_and_bundle_are_checked_before_tool_or_key_access() -> Result<()> {
    for endpoint in [
        "ws://-.example:1",
        "ws://example:+80",
        "wss://example..com:80",
        "ws://user@device:1",
    ] {
        let mut device = profile();
        device.endpoint = endpoint.into();
        assert_eq!(device.endpoint().unwrap_err().code, status::INVALID);
    }
    let err = IosDevice::with_tool(
        profile(),
        "org.bad\".id",
        |_| panic!(),
        None,
        Box::new(|_, _, _| panic!()),
    )
    .err()
    .unwrap();
    assert_eq!(err.operation, "iOS bundle identifier");
    assert_eq!(
        MacRuntimeKeyStore::read("invalid account!")
            .unwrap_err()
            .code,
        status::INVALID
    );
    #[cfg(not(target_os = "macos"))]
    {
        assert_eq!(
            MacRuntimeKeyStore::read("dev/gua").unwrap_err().code,
            status::UNSUPPORTED
        );
        assert_eq!(
            IosDevice::open(profile(), "org.example.game", |_| panic!(), None)
                .err()
                .unwrap()
                .code,
            status::UNSUPPORTED
        );
    }
    Ok(())
}
