use gua_sdk::{
    Result,
    testing::{execution::*, *},
};
use std::{net::TcpListener, path::Path, time::Duration};

pub fn run(game: &Path, sha256: &str, data: &Path) -> Result<()> {
    let port = TcpListener::bind("127.0.0.1:0")?.local_addr()?.port();
    let file = game.file_name().unwrap();
    let source = Product::new(file, file, sha256);
    let host = ExecutionHost {
        reservation_directory: data.join("devices"),
        product_root: game.parent().unwrap().into(),
    };
    let device = Uuid::from_u128(55);
    let wait = Wait::new(Duration::from_secs(10));
    let id = host.run(
        |_| Ok(source),
        device,
        StartMode::Launch,
        || Ok(LocalProcess::new([port.to_string()])),
        &wait,
        |verified, process, deadline| {
            let id = process.pid().unwrap();
            let client = deadline.connect_loopback(port, &["virtual_clock_v1"])?;
            let mut attached = LocalProcess::new(Vec::<String>::new());
            assert!(
                attached
                    .start(StartMode::Attach(std::process::id()), verified, deadline)
                    .is_err()
            );
            attached.start(StartMode::Attach(id), verified, deadline)?;
            assert_eq!(attached.pid(), Some(id));
            attached.close()?;
            assert!(DeviceReservation::acquire(&host.reservation_directory, device).is_err());
            let completion = Locator::id("start").click(&client, &deadline.remaining()?)?;
            assert_eq!(completion.request_id(), 1);
            assert_eq!(completion.details()["hostConfirmed"], true);
            Locator::id("ready").resolve(&client, &deadline.remaining()?)?;
            Ok(id)
        },
    )?;
    assert!(
        !host
            .reservation_directory
            .join(format!("{device}.lock"))
            .exists()
    );
    let deadline = Deadline::new(&wait)?;
    let verified = Product::new(file, file, sha256).verify(&host.product_root, &deadline)?;
    let mut detached = LocalProcess::new(Vec::<String>::new());
    assert!(
        detached
            .start(StartMode::Attach(id), &verified, &deadline)
            .is_err()
    );
    println!("Verified product, reservation, launch, non-owning attach and owned process exit");
    Ok(())
}
