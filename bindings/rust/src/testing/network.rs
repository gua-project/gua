use super::*;
use rustls::{
    ClientConfig, ClientConnection, RootCertStore, StreamOwned,
    pki_types::{CertificateDer, ServerName, pem::PemObject},
};
use std::{
    io::{Read, Write},
    net::{Shutdown, SocketAddr, TcpStream},
    thread::{self, JoinHandle},
    time::Instant,
};
use zeroize::{Zeroize, Zeroizing};

/// Network never falls back to Loopback or retries without authentication.
pub enum NetworkSecurity<'a> {
    /// WS exposes the key and all observations on the wire.
    TrustedIsolatedLan,
    /// WSS. A supplied CA replaces system roots, hostname verification stays on.
    Tls {
        server_name: &'a str,
        ca_pem: Option<&'a [u8]>,
    },
}

struct Pump(NonNull<gua_testing_stream_t>);
// SAFETY: exclusive ownership moves to the I/O thread. The queue is shared
// with, but lives independently of, the opaque native client.
unsafe impl Send for Pump {}
impl Drop for Pump {
    fn drop(&mut self) {
        unsafe { gua_testing_stream_destroy(self.0.as_ptr()) }
    }
}
impl Pump {
    fn run(self, mut stream: impl Read + Write) {
        let mut buf = [0u8; 16 * 1024];
        loop {
            // SAFETY: neither take nor complete retains the caller's buffer.
            let n = unsafe {
                gua_testing_stream_take_v1(self.0.as_ptr(), buf.as_mut_ptr(), buf.len() as i32)
            };
            if n == 0 {
                break;
            }
            let size = n.unsigned_abs() as usize;
            if size > buf.len() {
                break;
            }
            let done = if n > 0 {
                stream
                    .write_all(&buf[..size])
                    .and_then(|_| stream.flush())
                    .map(|_| size)
            } else {
                stream.read(&mut buf[..size])
            };
            let Ok(done) = done else {
                break;
            };
            if done == 0 {
                break;
            }
            unsafe { gua_testing_stream_complete_v1(self.0.as_ptr(), buf.as_ptr(), done as i32) }
            buf[..size].zeroize();
        }
    }
}

pub(super) struct Transport {
    shutdown: TcpStream,
    worker: Option<JoinHandle<()>>,
}
impl Transport {
    pub(super) fn interrupt(&self) {
        let _ = self.shutdown.shutdown(Shutdown::Both);
    }
}
impl Drop for Transport {
    fn drop(&mut self) {
        // Client destruction wakes take. Shutdown also wakes blocking socket I/O.
        self.interrupt();
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

fn tls(name: &str, ca: Option<&[u8]>) -> Result<ClientConnection> {
    let server_name =
        ServerName::try_from(name.to_owned()).map_err(|_| Error::invalid("TLS name"))?;
    let mut roots = RootCertStore::empty();
    if let Some(pem) = ca {
        let cert = CertificateDer::from_pem_slice(pem).map_err(|_| Error::invalid("CA PEM"))?;
        roots
            .add(cert)
            .map_err(|_| Error::invalid("CA certificate"))?;
    } else {
        roots.add_parsable_certificates(rustls_native_certs::load_native_certs().certs);
    }
    if roots.is_empty() {
        return Err(Error::invalid("TLS trust store"));
    }
    // Select an explicit provider without changing the consumer's global
    // rustls settings. The portable ring provider does not offer hybrid PQ.
    #[allow(deprecated, reason = "ring remains supported for conventional TLS")]
    let config =
        ClientConfig::builder_with_provider(Arc::new(rustls::crypto::ring::default_provider()))
            .with_safe_default_protocol_versions()
            .map_err(|_| Error::invalid("TLS configuration"))?
            .with_root_certificates(roots)
            .with_no_client_auth();
    ClientConnection::new(Arc::new(config), server_name).map_err(|_| Error::invalid("TLS client"))
}

impl Client {
    /// Connect directly to an already resolved address. Supply the key out of
    /// band. The TLS name is the verification identity, never a URL. The OS
    /// TCP connect is bounded by the timeout and checks cancellation on return.
    pub fn network(
        address: SocketAddr,
        key: &str,
        security: NetworkSecurity<'_>,
        wait: &Wait,
    ) -> Result<Self> {
        Self::network_on(address, key, security, wait, None)
    }

    // Execution can wait for a freshly launched listener before requesting
    // the key. Authentication and verification never enter the retry loop.
    pub(super) fn network_on(
        address: SocketAddr,
        key: &str,
        security: NetworkSecurity<'_>,
        wait: &Wait,
        socket: Option<TcpStream>,
    ) -> Result<Self> {
        check_build()?;
        wait.options()?;
        let start = Instant::now();
        let remaining = || {
            if wait.cancel.as_ref().is_some_and(CancelToken::is_cancelled) {
                return Err(Error::new("network", status::CANCELLED));
            }
            wait.timeout
                .checked_sub(start.elapsed())
                .filter(|d| !d.is_zero())
                .ok_or(Error::new("network", status::TIMEOUT))
        };
        remaining()?;
        if address.port() == 0
            || key.len() != 64
            || !key
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        {
            return Err(Error::invalid("network endpoint"));
        }
        let (authority, session) = match security {
            NetworkSecurity::TrustedIsolatedLan => (address.to_string(), None),
            NetworkSecurity::Tls {
                server_name,
                ca_pem,
            } => {
                if server_name.to_ascii_lowercase().contains(key) {
                    return Err(Error::invalid("TLS name"));
                }
                let identity = match server_name.parse::<std::net::Ipv6Addr>() {
                    Ok(ip) => format!("[{ip}]"),
                    Err(_) => server_name.to_owned(),
                };
                (
                    format!("{identity}:{}", address.port()),
                    Some(tls(server_name, ca_pem)?),
                )
            }
        };
        let authority = cstr(&authority)?;
        let key = Zeroizing::new(cstr(key)?.into_bytes_with_nul());
        let socket = match socket {
            Some(socket) => socket,
            None => TcpStream::connect_timeout(&address, remaining()?).map_err(|e| {
                let code = if e.kind() == std::io::ErrorKind::TimedOut {
                    status::TIMEOUT
                } else {
                    status::DISCONNECTED
                };
                Error::new("connect", code)
            })?,
        };
        let shutdown = socket
            .try_clone()
            .map_err(|_| Error::new("socket", status::INTERNAL))?;
        let _ = socket.set_nodelay(true);
        let mut stream = ptr::null_mut();
        let raw = unsafe { gua_testing_stream_v1(&mut stream) };
        let mut client = Self::from_raw(raw, None)?;
        let pump = Pump(NonNull::new(stream).ok_or(Error::new("stream", status::INTERNAL))?);
        let worker = thread::Builder::new()
            .name("gua-network".into())
            .spawn(move || match session {
                Some(conn) => pump.run(StreamOwned::new(conn, socket)),
                None => pump.run(socket),
            })
            .map_err(|_| Error::new("network worker", status::INTERNAL))?;
        Arc::get_mut(&mut client.0)
            .unwrap()
            .get_mut()
            .unwrap()
            .transport = Some(Transport {
            shutdown,
            worker: Some(worker),
        });
        let mut budget = wait.clone();
        budget.timeout = remaining()?;
        let options = cstr(&budget.options()?.to_string())?;
        let ack = client.call("authenticate", |raw| unsafe {
            gua_testing_authenticate_v1(
                raw,
                authority.as_ptr(),
                key.as_ptr().cast(),
                options.as_ptr(),
                budget.token(),
            )
        })?;
        if ack.details["authenticated"] != true {
            return Err(Error::new("authenticate", status::UNCONFIRMED));
        }
        Ok(client)
    }
}
