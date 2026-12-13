//! Optional host-side execution. Store products and profile files only in
//! administrator-controlled directories. Providers run trusted builds.
use super::*;
use command_group::{CommandGroup, GroupChild};
use sha2::{Digest, Sha256};
use std::{
    ffi::OsString,
    fs::{self, File},
    io::Read,
    path::{Component, Path, PathBuf},
    process::{Command, ExitStatus},
};
pub use uuid::Uuid;
mod checkout;
mod device;
pub use super::Deadline;
pub use checkout::*;
pub use device::*;

pub struct Product {
    pub product_path: PathBuf,
    pub entry_point: PathBuf,
    pub sha256: String,
    pub commit_sha: Option<String>,
    pub sources: Option<CheckoutSources>,
}

pub struct VerifiedProduct {
    pub path: PathBuf,
    pub entry_point: PathBuf,
    pub sha256: String,
    pub commit_sha: Option<String>,
    pub sources: Option<CheckoutSources>,
}
fn hex(value: &str, n: usize) -> bool {
    value.len() == n && value.bytes().all(|c| c.is_ascii_hexdigit())
}

fn resolve(root: &Path, relative: &Path) -> Result<PathBuf> {
    if !root.is_absolute()
        || relative.as_os_str().is_empty()
        || relative.to_string_lossy().trim().is_empty()
    {
        return Err(Error::invalid("product root or path"));
    }
    let mut path = root.to_owned();
    let mut parts = relative.components();
    loop {
        let meta = path.symlink_metadata()?;
        #[cfg(windows)]
        let linked = {
            use std::os::windows::fs::MetadataExt;
            meta.file_attributes() & 0x400 != 0
        };
        #[cfg(not(windows))]
        let linked = meta.is_symlink();
        if linked {
            return Err(Error::invalid("linked product"));
        }
        match parts.next() {
            None => break,
            Some(Component::Normal(c)) if !c.to_string_lossy().contains(':') => path.push(c),
            Some(Component::CurDir) => continue,
            _ => return Err(Error::invalid("product path outside root")),
        }
    }
    let canonical = path.canonicalize()?;
    if !canonical.starts_with(root.canonicalize()?) {
        return Err(Error::invalid("product outside root"));
    }
    Ok(canonical)
}
impl Product {
    pub fn new(
        path: impl Into<PathBuf>,
        entry: impl Into<PathBuf>,
        sha256: impl Into<String>,
    ) -> Self {
        Self {
            product_path: path.into(),
            entry_point: entry.into(),
            sha256: sha256.into(),
            commit_sha: None,
            sources: None,
        }
    }
    pub fn verify(&self, root: &Path, deadline: &Deadline) -> Result<VerifiedProduct> {
        deadline.remaining()?;
        if !hex(&self.sha256, 64) || self.commit_sha.as_deref().is_some_and(|c| !hex(c, 40)) {
            return Err(Error::invalid("product digest or commit"));
        }
        let path = resolve(root, &self.product_path)?;
        let entry = resolve(root, &self.entry_point)?;
        if !entry.starts_with(&path) || !entry.is_file() {
            return Err(Error::invalid("product entry point"));
        }
        let mut digest = Sha256::new();
        let mut file = File::open(&entry)?;
        let mut buf = [0; 32768];
        loop {
            deadline.remaining()?;
            let n = file.read(&mut buf)?;
            if n == 0 {
                break;
            }
            digest.update(&buf[..n]);
        }
        let sha256 = format!("{:X}", digest.finalize());
        if !self.sha256.eq_ignore_ascii_case(&sha256) {
            return Err(Error::new("product hash mismatch", status::REJECTED));
        }
        Ok(VerifiedProduct {
            path,
            entry_point: entry,
            sha256,
            commit_sha: self.commit_sha.clone(),
            sources: self.sources.clone(),
        })
    }
}

pub struct DeviceReservation(Option<PathBuf>);
impl DeviceReservation {
    pub fn acquire(directory: &Path, id: Uuid) -> Result<Self> {
        if id.is_nil() {
            return Err(Error::invalid("device ID"));
        }
        fs::create_dir_all(directory)?;
        let marker = directory.canonicalize()?.join(format!("{id}.lock"));
        File::create_new(&marker).map_err(|e| {
            if e.kind() == std::io::ErrorKind::AlreadyExists {
                Error::new("device reserved", status::REJECTED)
            } else {
                e.into()
            }
        })?;
        Ok(Self(Some(marker)))
    }
    pub fn release(&mut self) -> Result<()> {
        if let Some(path) = self.0.take() {
            fs::remove_file(path)?;
        }
        Ok(())
    }
}
impl Drop for DeviceReservation {
    fn drop(&mut self) {
        let _ = self.release();
    }
}

#[derive(Clone, Copy)]
pub enum StartMode {
    Launch,
    Attach(u32),
    AttachRuntime,
}

/// Provider-specific deployment and lifetime. Close must also work after
/// partial deployment and does not share the caller's cancellation token.
pub trait DeviceSession {
    /// A preconfigured device must match the acquired reservation.
    fn device_id(&self) -> Option<Uuid> {
        None
    }
    fn deploy(&mut self, _product: &VerifiedProduct, _deadline: &Deadline) -> Result<()> {
        Ok(())
    }
    fn start(
        &mut self,
        mode: StartMode,
        product: &VerifiedProduct,
        deadline: &Deadline,
    ) -> Result<()>;
    fn close(&mut self) -> Result<()>;
}
struct Reserved<S: DeviceSession> {
    session: S,
    reservation: DeviceReservation,
}
impl<S: DeviceSession> Reserved<S> {
    fn finish(&mut self) -> Result<()> {
        if self.reservation.0.is_none() {
            return Ok(());
        }
        // Retain the cross-language marker if cleanup fails or panics.
        let marker = self.reservation.0.take();
        self.session.close()?;
        self.reservation.0 = marker;
        self.reservation.release()
    }
}
impl<S: DeviceSession> Drop for Reserved<S> {
    fn drop(&mut self) {
        let _ = self.finish();
    }
}

pub struct ExecutionHost {
    pub reservation_directory: PathBuf,
    pub product_root: PathBuf,
}
impl ExecutionHost {
    /// A source can return an existing Product or call GitBuild::acquire.
    /// Reserve before opening the device. Re-verify after deployment.
    pub fn run<S: DeviceSession, T>(
        &self,
        source: impl FnOnce(&Deadline) -> Result<Product>,
        device: Uuid,
        mode: StartMode,
        open: impl FnOnce() -> Result<S>,
        wait: &Wait,
        adapter: impl FnOnce(&VerifiedProduct, &mut S, &Deadline) -> Result<T>,
    ) -> Result<T> {
        if matches!(mode, StartMode::Attach(0)) {
            return Err(Error::invalid("process ID"));
        }
        let deadline = Deadline::new(wait)?;
        let product = source(&deadline)?;
        let mut verified = product.verify(&self.product_root, &deadline)?;
        let reservation = DeviceReservation::acquire(&self.reservation_directory, device)?;
        let mut active = Reserved {
            session: open()?,
            reservation,
        };
        let primary = (|| {
            if active.session.device_id().is_some_and(|id| id != device) {
                return Err(Error::new("device reservation mismatch", status::REJECTED));
            }
            if matches!(mode, StartMode::Launch) {
                active.session.deploy(&verified, &deadline)?;
                verified = product.verify(&self.product_root, &deadline)?;
            }
            deadline.remaining()?;
            active.session.start(mode, &verified, &deadline)?;
            deadline.remaining()?;
            let value = adapter(&verified, &mut active.session, &deadline)?;
            deadline.remaining()?;
            Ok(value)
        })();
        match (primary, active.finish()) {
            (Ok(v), Ok(())) => Ok(v),
            (Err(mut e), Err(teardown)) => {
                e.details = json!({"primary":e.details,"cleanupError":teardown.code,"reservationRetained":true});
                Err(e)
            }
            (Err(e), _) | (_, Err(e)) => Err(e),
        }
    }
}

pub struct LocalProcess {
    args: Vec<OsString>,
    pid: Option<u32>,
    owned: Option<GroupChild>,
}
impl LocalProcess {
    pub fn new(args: impl IntoIterator<Item = impl Into<OsString>>) -> Self {
        Self {
            args: args.into_iter().map(Into::into).collect(),
            pid: None,
            owned: None,
        }
    }
    pub fn pid(&self) -> Option<u32> {
        self.pid
    }
    pub fn wait(&mut self, deadline: &Deadline) -> Result<ExitStatus> {
        let child = self
            .owned
            .as_mut()
            .ok_or(Error::invalid("process not owned"))?;
        wait_for_exit(child, deadline)
    }
}
fn wait_for_exit(child: &mut GroupChild, deadline: &Deadline) -> Result<ExitStatus> {
    loop {
        deadline.remaining()?;
        if let Some(code) = child.try_wait()? {
            return Ok(code);
        }
        deadline.pause()?;
    }
}
fn stop(child: &mut GroupChild) -> Result<()> {
    if child.try_wait()?.is_none() {
        if let Err(e) = child.kill()
            && child.try_wait()?.is_none()
        {
            return Err(e.into());
        }
        child.wait()?;
    }
    Ok(())
}
impl DeviceSession for LocalProcess {
    fn start(
        &mut self,
        mode: StartMode,
        product: &VerifiedProduct,
        deadline: &Deadline,
    ) -> Result<()> {
        use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};
        deadline.remaining()?;
        if self.pid.is_some() {
            return Err(Error::invalid("process already started"));
        }
        match mode {
            StartMode::Attach(id) if id != 0 => {
                let pid = Pid::from_u32(id);
                let mut system = System::new();
                system.refresh_processes_specifics(
                    ProcessesToUpdate::Some(&[pid]),
                    true,
                    ProcessRefreshKind::nothing().with_exe(UpdateKind::Always),
                );
                let current = system
                    .process(pid)
                    .and_then(|p| p.exe())
                    .and_then(|path| path.canonicalize().ok());
                if current.as_ref() != Some(&product.entry_point) {
                    return Err(Error::new("attached executable mismatch", status::REJECTED));
                }
                self.pid = Some(id);
            }
            StartMode::Launch => {
                let process = Command::new(&product.entry_point)
                    .current_dir(
                        product
                            .entry_point
                            .parent()
                            .ok_or(Error::invalid("working directory"))?,
                    )
                    .args(&self.args)
                    .group_spawn()?;
                self.pid = Some(process.id());
                self.owned = Some(process);
            }
            _ => return Err(Error::new("local start mode", status::UNSUPPORTED)),
        }
        Ok(())
    }
    fn close(&mut self) -> Result<()> {
        if let Some(child) = self.owned.as_mut() {
            stop(child)?;
        }
        self.owned = None;
        self.pid = None;
        Ok(())
    }
}
impl Drop for LocalProcess {
    fn drop(&mut self) {
        let _ = self.close();
    }
}
