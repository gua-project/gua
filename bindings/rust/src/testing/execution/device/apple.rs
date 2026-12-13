//! Xcode and Keychain integrations are available to a macOS execution host.
//! Nothing is read from a key store unless the caller selects it.
use super::*;
use std::process::Stdio;

pub struct MacRuntimeKeyStore;

impl MacRuntimeKeyStore {
    /// Pass this function to RuntimeDevice::connect or IosDevice::open. Only the
    /// existing runtime key service is queried. The caller must clear the bytes.
    pub fn read(reference: &str) -> Result<Vec<u8>> {
        if !valid_reference(reference) {
            return Err(Error::invalid("runtime key reference"));
        }
        #[cfg(target_os = "macos")]
        {
            use security_framework::passwords::get_generic_password;
            use zeroize::Zeroize;
            let mut key = get_generic_password("Gua.Playtest.RuntimeNetwork", reference)
                .map_err(|_| Error::new("macOS runtime key", status::REJECTED))?;
            if key.len() != 64
                || !key
                    .iter()
                    .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(b))
            {
                key.zeroize();
                return Err(Error::invalid("runtime key"));
            }
            Ok(key)
        }
        #[cfg(not(target_os = "macos"))]
        Err(Error::new("macOS Keychain", status::UNSUPPORTED))
    }
}

const XCRUN: &str = "/usr/bin/xcrun";
const CODESIGN: &str = "/usr/bin/codesign";
type Tool = Box<dyn FnMut(&str, &[OsString], &Deadline) -> Result<()>>;

fn run_tool(tool: &str, args: &[OsString], deadline: &Deadline) -> Result<()> {
    deadline.remaining()?;
    let mut child = Command::new(tool)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .group_spawn()?;
    match wait_for_exit(&mut child, deadline) {
        Ok(exit) if exit.success() => Ok(()),
        Ok(_) => Err(Error::new("Xcode device command", status::REJECTED)),
        Err(e) => {
            stop(&mut child)?;
            Err(e)
        }
    }
}

/// Install a signed bundle or attach to an already registered iOS runtime.
/// Close via ExecutionHost so an uncertain command retains the reservation.
pub struct IosDevice<F: FnMut(&str) -> Result<Vec<u8>>> {
    session: RuntimeSession<F>,
    bundle_id: String,
    owned: Option<i32>,
    unconfirmed: bool,
    tool: Tool,
}

impl<F: FnMut(&str) -> Result<Vec<u8>>> IosDevice<F> {
    pub fn open(
        profile: RuntimeDevice,
        bundle_id: &str,
        read_key: F,
        ca_pem: Option<Vec<u8>>,
    ) -> Result<Self> {
        if !cfg!(target_os = "macos") {
            return Err(Error::new("Xcode on macOS", status::UNSUPPORTED));
        }
        Self::with_tool(profile, bundle_id, read_key, ca_pem, Box::new(run_tool))
    }
    fn with_tool(
        profile: RuntimeDevice,
        bundle_id: &str,
        read_key: F,
        ca_pem: Option<Vec<u8>>,
        tool: Tool,
    ) -> Result<Self> {
        profile.endpoint()?;
        if !bundle_id.contains('.')
            || bundle_id.split('.').any(|part| {
                part.is_empty() || !part.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
            })
        {
            return Err(Error::invalid("iOS bundle identifier"));
        }
        Ok(Self {
            session: RuntimeSession::new(profile, read_key, ca_pem),
            bundle_id: bundle_id.into(),
            owned: None,
            unconfirmed: false,
            tool,
        })
    }
    pub fn client(&self) -> Result<&Client> {
        self.session.client()
    }
    fn ready(&self) -> Result<()> {
        if self.unconfirmed || self.owned.is_some() || self.session.client.is_some() {
            return Err(Error::new("iOS session busy", status::REJECTED));
        }
        Ok(())
    }
    fn launch(&mut self, deadline: &Deadline) -> Result<()> {
        let output = tempfile::NamedTempFile::new()?;
        let args = [
            "devicectl".into(),
            "--timeout".into(),
            "30".into(),
            "--json-output".into(),
            output.path().into(),
            "device".into(),
            "process".into(),
            "launch".into(),
            "--device".into(),
            self.session.profile.device_id.to_string().into(),
            self.bundle_id.clone().into(),
        ];
        deadline.remaining()?;
        // After launch starts, learn the PID even if the run gets cancelled.
        // A missing or invalid result never authorizes termination by bundle ID.
        self.unconfirmed = true;
        (self.tool)(
            XCRUN,
            &args,
            &Deadline::new(&Wait::new(Duration::from_secs(35)))?,
        )?;
        let invalid = || Error::new("iOS launch identity", status::UNCONFIRMED);
        let file = File::open(output.path()).map_err(|_| invalid())?;
        if file.metadata().map_err(|_| invalid())?.len() > 1024 * 1024 {
            return Err(invalid());
        }
        let result: Json =
            serde_json::from_reader(file.take(1024 * 1024)).map_err(|_| invalid())?;
        let pid = result["result"]["process"]["processIdentifier"]
            .as_i64()
            .and_then(|v| i32::try_from(v).ok())
            .filter(|&v| v > 0)
            .ok_or_else(invalid)?;
        self.owned = Some(pid);
        self.unconfirmed = false;
        Ok(())
    }
}

impl<F: FnMut(&str) -> Result<Vec<u8>>> DeviceSession for IosDevice<F> {
    fn device_id(&self) -> Option<Uuid> {
        self.session.device_id()
    }
    fn deploy(&mut self, product: &VerifiedProduct, deadline: &Deadline) -> Result<()> {
        self.ready()?;
        let app = &product.path;
        if !app.is_dir()
            || !app
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("app"))
            || product.entry_point.parent() != Some(app.as_path())
            || !product.entry_point.is_file()
        {
            return Err(Error::invalid("iOS app bundle"));
        }
        let executable = product
            .entry_point
            .file_name()
            .and_then(|s| s.to_str())
            .filter(|s| {
                !s.is_empty()
                    && s.bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b"_. -".contains(&b))
            })
            .ok_or(Error::invalid("iOS bundle executable"))?;
        let bundle = &self.bundle_id;
        let requirement = format!(
            r#"=identifier "{bundle}" and info[CFBundleIdentifier] = "{bundle}" and info[CFBundleExecutable] = "{executable}""#
        );
        (self.tool)(
            CODESIGN,
            &[
                "--verify".into(),
                "--strict".into(),
                "-R".into(),
                requirement.into(),
                app.into(),
            ],
            deadline,
        )?;
        deadline.remaining()?;
        self.unconfirmed = true;
        (self.tool)(
            XCRUN,
            &[
                "devicectl".into(),
                "device".into(),
                "install".into(),
                "app".into(),
                "--device".into(),
                self.session.profile.device_id.to_string().into(),
                app.into(),
            ],
            deadline,
        )?;
        self.unconfirmed = false;
        Ok(())
    }
    fn start(&mut self, mode: StartMode, _: &VerifiedProduct, deadline: &Deadline) -> Result<()> {
        self.ready()?;
        let launch = match mode {
            StartMode::Launch => {
                self.launch(deadline)?;
                true
            }
            StartMode::AttachRuntime => false,
            _ => return Err(Error::new("iOS start mode", status::UNSUPPORTED)),
        };
        self.session.client = Some(self.session.profile.connect_runtime(
            &mut self.session.read_key,
            self.session.ca_pem.as_deref(),
            deadline,
            launch,
        )?);
        Ok(())
    }
    fn close(&mut self) -> Result<()> {
        self.session.close()?;
        if self.unconfirmed {
            return Err(Error::new("iOS command outcome", status::UNCONFIRMED));
        }
        if let Some(pid) = self.owned.take() {
            self.unconfirmed = true;
            (self.tool)(
                XCRUN,
                &[
                    "devicectl".into(),
                    "--timeout".into(),
                    "15".into(),
                    "device".into(),
                    "process".into(),
                    "terminate".into(),
                    "--device".into(),
                    self.session.profile.device_id.to_string().into(),
                    "--pid".into(),
                    pid.to_string().into(),
                ],
                &Deadline::new(&Wait::new(Duration::from_secs(20)))?,
            )?;
            self.unconfirmed = false;
        }
        Ok(())
    }
}

impl<F: FnMut(&str) -> Result<Vec<u8>>> Drop for IosDevice<F> {
    fn drop(&mut self) {
        let _ = self.close();
    }
}

#[cfg(test)]
mod tests;
