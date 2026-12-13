use super::*;
use std::{
    io::{ErrorKind, Write},
    net::{Ipv6Addr, SocketAddr, TcpStream, ToSocketAddrs},
};
use zeroize::Zeroizing;

mod apple;
pub use apple::*;

fn valid_reference(name: &str) -> bool {
    (1..=256).contains(&name.len())
        && name
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'-' | b'.' | b'/'))
}

// DNS is provided by the OS. Bound the caller's wait even when the system
// resolver is slow. No key or session is shared with the resolver.
fn resolve_addresses(host: &str, port: u16, deadline: &Deadline) -> Result<Vec<SocketAddr>> {
    if let Ok(ip) = host.parse() {
        return Ok(vec![SocketAddr::new(ip, port)]);
    }
    let (tx, rx) = std::sync::mpsc::channel();
    let name = host.to_owned();
    thread::Builder::new()
        .name("gua-runtime-dns".into())
        .spawn(move || {
            let _ = tx.send(
                (name.as_str(), port)
                    .to_socket_addrs()
                    .map(|addrs| addrs.collect::<Vec<_>>()),
            );
        })?;
    loop {
        let timeout = deadline.remaining()?.timeout.min(Duration::from_millis(20));
        match rx.recv_timeout(timeout) {
            Ok(Ok(addrs)) if !addrs.is_empty() => return Ok(addrs),
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => (),
            _ => return Err(Error::new("runtime name", status::DISCONNECTED)),
        }
    }
}

fn wait_for_listener(
    addresses: &[SocketAddr],
    launch: bool,
    deadline: &Deadline,
) -> Result<TcpStream> {
    loop {
        let mut unavailable = false;
        for address in addresses {
            match TcpStream::connect_timeout(address, deadline.remaining()?.timeout) {
                Ok(socket) => return Ok(socket),
                Err(e) => {
                    deadline.remaining()?;
                    unavailable |= matches!(
                        e.kind(),
                        ErrorKind::ConnectionRefused
                            | ErrorKind::ConnectionReset
                            | ErrorKind::ConnectionAborted
                    );
                }
            }
        }
        if !launch || !unavailable {
            return Err(Error::new("connect", status::DISCONNECTED));
        }
        let start = Instant::now();
        while start.elapsed() < Duration::from_millis(250) {
            deadline.pause()?;
        }
    }
}

/// A .NET-compatible profile contains a key *reference*, never its contents.
#[derive(Clone)]
pub struct RuntimeDevice {
    pub device_id: Uuid,
    pub endpoint: String,
    pub trusted_isolated_lan: bool,
    pub expected_build: String,
    pub runtime_key_reference: String,
}
impl RuntimeDevice {
    fn endpoint(&self) -> Result<(&str, u16, bool)> {
        let error = || Error::invalid("runtime device");
        if self.device_id.is_nil()
            || !(1..=80).contains(&self.expected_build.len())
            || !self
                .expected_build
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'-'))
            || !valid_reference(&self.runtime_key_reference)
        {
            return Err(error());
        }
        let (scheme, authority) = self.endpoint.split_once("://").ok_or_else(error)?;
        let tls = match scheme {
            "wss" => true,
            "ws" if self.trusted_isolated_lan => false,
            _ => return Err(error()),
        };
        let (host, port) = authority
            .strip_suffix('/')
            .unwrap_or(authority)
            .rsplit_once(':')
            .ok_or_else(error)?;
        if !port.bytes().all(|b| b.is_ascii_digit()) {
            return Err(error());
        }
        let port = port.parse::<u16>().map_err(|_| error())?;
        if host.is_empty() || port == 0 {
            return Err(error());
        }
        let name = if let Some(ip) = host.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
            ip.parse::<Ipv6Addr>().map_err(|_| error())?;
            ip
        } else {
            if host.len() > 254
                || host.trim_end_matches('.').is_empty()
                || host
                    .strip_suffix('.')
                    .unwrap_or(host)
                    .split('.')
                    .any(|label| {
                        label.is_empty()
                            || label.len() > 63
                            || label.starts_with('-')
                            || label.ends_with('-')
                    })
                || !host
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'.' | b'-'))
            {
                return Err(error());
            }
            host
        };
        Ok((name, port, tls))
    }

    /// The host resolves the reference using its own key store, not command
    /// line arguments or a field in the saved profile. Verify the unique
    /// playtest-build marker before returning a usable connection.
    pub fn connect(
        &self,
        read_key: impl FnOnce(&str) -> Result<Vec<u8>>,
        ca_pem: Option<&[u8]>,
        deadline: &Deadline,
    ) -> Result<Client> {
        self.connect_runtime(read_key, ca_pem, deadline, false)
    }
    fn connect_runtime(
        &self,
        read_key: impl FnOnce(&str) -> Result<Vec<u8>>,
        ca_pem: Option<&[u8]>,
        deadline: &Deadline,
        launch: bool,
    ) -> Result<Client> {
        let mut budget = deadline.remaining()?;
        budget.timeout = budget.timeout.min(Duration::from_secs(10));
        let deadline = &Deadline::new(&budget)?;
        let (name, port, tls) = self.endpoint()?;
        let security = if tls {
            NetworkSecurity::Tls {
                server_name: name,
                ca_pem,
            }
        } else if ca_pem.is_none() {
            NetworkSecurity::TrustedIsolatedLan
        } else {
            return Err(Error::invalid("WS with trust anchor"));
        };
        deadline.remaining()?;
        let addresses = resolve_addresses(name, port, deadline)?;
        let socket = wait_for_listener(&addresses, launch, deadline)?;
        let endpoint = socket.peer_addr()?;
        deadline.remaining()?;
        let bytes = Zeroizing::new(
            read_key(&self.runtime_key_reference)
                .map_err(|_| Error::new("runtime key store", status::REJECTED))?,
        );
        let key = std::str::from_utf8(&bytes).map_err(|_| Error::invalid("runtime key"))?;
        let client = Client::network_on(
            endpoint,
            key,
            security,
            &deadline.remaining()?,
            Some(socket),
        )?;
        drop(bytes);
        let tree = client.tree(&deadline.remaining()?)?;
        let mut markers = tree["nodes"]
            .as_array()
            .ok_or(Error::invalid("runtime tree"))?
            .iter()
            .filter_map(|n| n["id"].as_str()?.strip_prefix("playtest-build."));
        if markers.next() != Some(self.expected_build.as_str()) || markers.next().is_some() {
            return Err(Error::new("runtime build mismatch", status::REJECTED));
        }
        Ok(client)
    }
    fn document(&self) -> Json {
        json!({"DeviceId":self.device_id.to_string(),"Endpoint":self.endpoint,"TrustedIsolatedLan":self.trusted_isolated_lan,
            "ExpectedBuild":self.expected_build,"RuntimeKeyReference":self.runtime_key_reference})
    }
}

struct RegistrationLock(File);

impl RegistrationLock {
    fn acquire(profile: &Path) -> Result<Self> {
        let file = File::options()
            .create(true)
            .truncate(false)
            .write(true)
            .open(profile.with_extension("json.lock"))?;
        match file.try_lock() {
            Ok(()) => Ok(Self(file)),
            Err(fs::TryLockError::WouldBlock) => {
                Err(Error::new("profile locked", status::REJECTED))
            }
            Err(fs::TryLockError::Error(e)) => Err(e.into()),
        }
    }
}

impl Drop for RegistrationLock {
    fn drop(&mut self) {
        // Closing this handle alone can leave the lock held while a child
        // process still has a duplicate. End ownership on every return path.
        let _ = self.0.unlock();
    }
}

#[test]
fn registration_lock_ends_even_when_another_handle_survives() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let profile = dir.path().join("device.json");
    let first = RegistrationLock::acquire(&profile)?;
    let duplicate = first.0.try_clone()?;
    let conflict = RegistrationLock::acquire(&profile)
        .err()
        .expect("concurrent registration");
    assert_eq!(
        (conflict.operation, conflict.code),
        ("profile locked", status::REJECTED)
    );
    drop(first);
    let _second = RegistrationLock::acquire(&profile)?;
    drop(duplicate);
    Ok(())
}

pub struct DeviceRegistry(pub PathBuf);
impl DeviceRegistry {
    fn path(&self, name: &str) -> Result<PathBuf> {
        if !(1..=48).contains(&name.len())
            || !name.as_bytes()[0].is_ascii_alphanumeric()
            || !name
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'_' | b'-'))
            || Uuid::parse_str(name).is_ok()
        {
            return Err(Error::invalid("device name"));
        }
        Ok(self.0.join(format!("{name}.json")))
    }
    pub fn load(&self, name: &str) -> Result<RuntimeDevice> {
        let data: Json = serde_json::from_slice(&fs::read(self.path(name)?)?)?;
        let error = || Error::invalid("device profile");
        let text = |key: &str| data[key].as_str().ok_or_else(error);
        let profile = RuntimeDevice {
            device_id: Uuid::parse_str(text("DeviceId")?).map_err(|_| error())?,
            endpoint: text("Endpoint")?.to_owned(),
            trusted_isolated_lan: data["TrustedIsolatedLan"].as_bool().ok_or_else(error)?,
            expected_build: text("ExpectedBuild")?.to_owned(),
            runtime_key_reference: text("RuntimeKeyReference")?.to_owned(),
        };
        profile.endpoint()?;
        Ok(profile)
    }
    pub fn register(
        &self,
        name: &str,
        profile: &RuntimeDevice,
        update: bool,
        read_key: impl FnOnce(&str) -> Result<Vec<u8>>,
        ca_pem: Option<&[u8]>,
        deadline: &Deadline,
    ) -> Result<()> {
        deadline.remaining()?;
        let path = self.path(name)?;
        profile.endpoint()?;
        fs::create_dir_all(&self.0)?;
        let _lock = RegistrationLock::acquire(&path)?;
        if path.try_exists()? != update || update && self.load(name)?.device_id != profile.device_id
        {
            return Err(Error::new("device registration conflict", status::REJECTED));
        }
        let _connection = profile.connect(read_key, ca_pem, deadline)?;
        let mut file = tempfile::NamedTempFile::new_in(&self.0)?;
        file.write_all(profile.document().to_string().as_bytes())?;
        file.as_file().sync_all()?;
        deadline.remaining()?;
        let result = if update {
            file.persist(path)
        } else {
            file.persist_noclobber(path)
        };
        result.map_err(|e| Error::from(e.error))?;
        Ok(())
    }
}

/// ExecutionHost adapter for an already provisioned remote device.
pub struct RuntimeSession<F> {
    profile: RuntimeDevice,
    read_key: F,
    ca_pem: Option<Vec<u8>>,
    client: Option<Client>,
}
impl<F: FnMut(&str) -> Result<Vec<u8>>> RuntimeSession<F> {
    pub fn new(profile: RuntimeDevice, read_key: F, ca_pem: Option<Vec<u8>>) -> Self {
        Self {
            profile,
            read_key,
            ca_pem,
            client: None,
        }
    }
    pub fn client(&self) -> Result<&Client> {
        self.client
            .as_ref()
            .ok_or(Error::invalid("device not started"))
    }
}
impl<F: FnMut(&str) -> Result<Vec<u8>>> DeviceSession for RuntimeSession<F> {
    fn device_id(&self) -> Option<Uuid> {
        Some(self.profile.device_id)
    }
    fn start(&mut self, mode: StartMode, _: &VerifiedProduct, deadline: &Deadline) -> Result<()> {
        if !matches!(mode, StartMode::AttachRuntime) || self.client.is_some() {
            return Err(Error::new("runtime start mode", status::UNSUPPORTED));
        }
        self.client = Some(self.profile.connect(
            &mut self.read_key,
            self.ca_pem.as_deref(),
            deadline,
        )?);
        Ok(())
    }
    fn close(&mut self) -> Result<()> {
        self.client = None;
        Ok(())
    }
}
