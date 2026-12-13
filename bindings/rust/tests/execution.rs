#![cfg(feature = "execution")]
use gua_sdk::{
    testing::{execution::*, *},
    *,
};
use sha2::{Digest, Sha256};
use std::{
    cell::Cell,
    fs,
    net::{Ipv4Addr, TcpListener},
    process::Command,
    time::Duration,
};

fn product() -> Product {
    Product::new(
        "app",
        "app/player",
        format!("{:x}", Sha256::digest(b"original")),
    )
}
struct Mutate<'a>(&'a Cell<u32>, bool);
impl DeviceSession for Mutate<'_> {
    fn deploy(&mut self, p: &VerifiedProduct, _: &Deadline) -> Result<()> {
        fs::write(&p.entry_point, b"changed")?;
        Ok(())
    }
    fn start(&mut self, _: StartMode, _: &VerifiedProduct, _: &Deadline) -> Result<()> {
        panic!("changed file launched")
    }
    fn close(&mut self) -> Result<()> {
        self.0.set(self.0.get() + 1);
        if self.1 {
            Err(std::io::Error::other("failed cleanup").into())
        } else {
            Ok(())
        }
    }
}

#[test]
fn verify_again_after_deploy_and_retain_reservation_on_failed_teardown() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let host = ExecutionHost {
        product_root: dir.path().to_owned(),
        reservation_directory: dir.path().join("locks"),
    };
    let id = Uuid::from_u128(41);
    let wait = Wait::default();
    let deadline = Deadline::new(&wait)?;
    fs::create_dir(dir.path().join("app"))?;
    fs::write(dir.path().join("outside"), b"original")?;
    let mut outside = product();
    outside.entry_point = "outside".into();
    assert!(outside.verify(dir.path(), &deadline).is_err());
    let counter = Cell::new(0);
    for fail in [false, true] {
        fs::write(dir.path().join("app/player"), b"original")?;
        let error = host
            .run(
                |_| Ok(product()),
                id,
                StartMode::Launch,
                || Ok(Mutate(&counter, fail)),
                &wait,
                |_, _, _| -> Result<()> { panic!() },
            )
            .unwrap_err();
        assert_eq!(error.code, status::REJECTED);
        assert_eq!(error.operation, "product hash mismatch");
        assert_eq!(
            host.reservation_directory
                .join(format!("{id}.lock"))
                .exists(),
            fail
        );
        if fail {
            assert_eq!(error.details["cleanupError"], status::STORAGE);
        }
    }
    assert_eq!(counter.get(), 2);
    let token = CancelToken::new()?;
    token.cancel();
    assert!(matches!(Deadline::new(&wait.cancelling(&token)),Err(e) if e.code==status::CANCELLED));
    Ok(())
}

#[test]
fn local_git_provider_requires_a_reachable_commit_and_preserves_sources() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let repo = dir.path().join("repo");
    fs::create_dir(&repo)?;
    let git = |args: &[&str]| {
        let out = Command::new("git")
            .current_dir(&repo)
            .args([
                "-c",
                "user.name=Test",
                "-c",
                "user.email=fixture@example.invalid",
                "-c",
                "commit.gpgSign=false",
                "-c",
                "core.hooksPath=disabled",
            ])
            .args(args)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8(out.stdout).unwrap().trim().to_owned()
    };
    git(&["init", "-q", "-b", "main", "--template="]);
    fs::write(repo.join("source.rs"), b"// tracked")?;
    git(&["add", "source.rs"]);
    git(&["commit", "--quiet", "-m", "試験用のソースを追加"]);
    let commit = git(&["rev-parse", "HEAD"]);
    let mut source = GitBuild {
        repository: repo.to_string_lossy().into_owned(),
        trusted_ref: "refs/heads/main".into(),
        commit_sha: commit.clone(),
        scratch_root: dir.path().join("scratch"),
        capture_sources: true,
    };
    let mut path = String::new();
    let deadline = Deadline::new(&Wait::new(Duration::from_secs(30)))?;
    let acquired = source.acquire(&deadline, |root, sha, _| {
        assert_eq!(sha, commit);
        let file = root.join("source.rs");
        assert_eq!(fs::read(&file)?, b"// tracked");
        path = file.to_string_lossy().into_owned();
        Ok(product())
    })?;
    assert_eq!(acquired.commit_sha.as_deref(), Some(commit.as_str()));
    assert!(!std::path::Path::new(&path).exists());
    let files = acquired.sources.unwrap();
    assert_eq!(files.resolve(&path).as_deref(), Some("source.rs"));
    assert!(
        files
            .resolve(&path.replace("source.rs", "not-tracked.rs"))
            .is_none()
    );
    assert!(
        files
            .resolve(&path.replace("source.rs", "../source.rs"))
            .is_none()
    );
    git(&["checkout", "-qb", "other"]);
    git(&[
        "commit",
        "--quiet",
        "--allow-empty",
        "-m",
        "別ブランチの試験",
    ]);
    source.commit_sha = git(&["rev-parse", "HEAD"]);
    assert!(
        matches!(source.acquire(&deadline,|_,_,_|panic!("untrusted commit built")),Err(e) if e.code==status::REJECTED)
    );
    assert_eq!(fs::read_dir(&source.scratch_root)?.count(), 0);
    Ok(())
}

#[test]
fn runtime_registry_authenticates_and_verifies_build_before_persisting() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let registry = DeviceRegistry(dir.path().into());
    let port = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?
        .local_addr()?
        .port();
    let rt = Runtime::new()?;
    rt.publish("fixture", &[Node::text("playtest-build.v1", "build")])?;
    let key = "a".repeat(64);
    rt.start_network(Ipv4Addr::LOCALHOST, port, &key, None)?;
    let mut device = RuntimeDevice {
        device_id: Uuid::from_u128(42),
        endpoint: format!("ws://127.0.0.1:{port}"),
        trusted_isolated_lan: false,
        expected_build: "v1".into(),
        runtime_key_reference: "test/key".into(),
    };
    let deadline = Deadline::new(&Wait::new(Duration::from_secs(8)))?;
    assert!(device.connect(|_| panic!(), None, &deadline).is_err());
    device.trusted_isolated_lan = true;
    let lookup = |name: &str| {
        assert_eq!(name, "test/key");
        Ok(key.clone().into_bytes())
    };
    device.expected_build = "v2".into();
    let err = registry
        .register("device", &device, false, lookup, None, &deadline)
        .unwrap_err();
    assert_eq!(err.operation, "runtime build mismatch");
    assert!(!dir.path().join("device.json").exists());
    device.expected_build = "v1".into();
    registry.register("device", &device, false, lookup, None, &deadline)?;
    let existing = registry
        .register("device", &device, false, |_| panic!(), None, &deadline)
        .unwrap_err();
    assert_eq!(existing.operation, "device registration conflict");
    assert_eq!(existing.code, status::REJECTED);
    let saved = registry.load("device")?;
    assert_eq!(saved.device_id, device.device_id);
    assert!(!fs::read_to_string(dir.path().join("device.json"))?.contains(&key));
    let mut session = RuntimeSession::new(saved, lookup, None);
    fs::create_dir(dir.path().join("app"))?;
    fs::write(dir.path().join("app/player"), b"original")?;
    let host = ExecutionHost {
        reservation_directory: dir.path().join("reservations"),
        product_root: dir.path().into(),
    };
    let mismatch: Result<()> = host.run(
        |_| Ok(product()),
        Uuid::from_u128(43),
        StartMode::AttachRuntime,
        || {
            Ok(RuntimeSession::new(
                device.clone(),
                |_| panic!("opened a different device"),
                None,
            ))
        },
        &deadline.remaining()?,
        |_, _, _| panic!("ran on a different device"),
    );
    let mismatch = mismatch.unwrap_err();
    assert_eq!(mismatch.operation, "device reservation mismatch");
    assert_eq!(mismatch.code, status::REJECTED);
    assert_eq!(fs::read_dir(&host.reservation_directory)?.count(), 0);
    session.start(
        StartMode::AttachRuntime,
        &product().verify(dir.path(), &deadline)?,
        &deadline,
    )?;
    assert_eq!(
        session.client()?.tree(&deadline.remaining()?)?["screen"],
        "fixture"
    );
    session.close()?;
    assert!(session.client().is_err());
    Ok(())
}
