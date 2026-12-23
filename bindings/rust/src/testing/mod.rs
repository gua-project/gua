//! Local Core and remote development-host automation. All matching, dispatch,
//! comparison, redaction and replay decisions use the shared Testing ABI.
use crate::{Context, Error, Json, Result, context::Core, ffi::*, json, support::*};
use std::{
    ffi::CStr,
    fmt,
    ptr::{self, NonNull},
    sync::{Arc, Mutex},
    thread,
    time::{Duration, Instant},
};

mod artifacts;
mod bridge;
mod dispatch;
#[cfg(feature = "execution")]
pub mod execution;
mod locator;
#[cfg(feature = "network")]
mod network;
mod pending;
mod receipt;
mod session;
mod timed;
mod trace;
pub use artifacts::*;
pub use bridge::*;
pub use dispatch::*;
pub use locator::*;
#[cfg(feature = "network")]
pub use network::NetworkSecurity;
pub use pending::*;
pub use receipt::{InputReceipt, UiReceipt};
pub use session::*;
pub use timed::*;
pub use trace::*;

/// Codes in Error.code for Testing operations. Core and Runtime have their own enums.
pub mod status {
    pub use crate::ffi::{
        GUA_TESTING_AMBIGUOUS as AMBIGUOUS, GUA_TESTING_CANCELLED as CANCELLED,
        GUA_TESTING_DISCONNECTED as DISCONNECTED, GUA_TESTING_FAILED as FAILED,
        GUA_TESTING_INTERNAL as INTERNAL, GUA_TESTING_INVALID as INVALID,
        GUA_TESTING_INVALID_RULE as INVALID_RULE, GUA_TESTING_REJECTED as REJECTED,
        GUA_TESTING_STORAGE as STORAGE, GUA_TESTING_TIMEOUT as TIMEOUT,
        GUA_TESTING_UNCONFIRMED as UNCONFIRMED, GUA_TESTING_UNSUPPORTED as UNSUPPORTED,
    };
}

struct OwnedResult(NonNull<gua_testing_result_t>);
// SAFETY: Testing results are immutable, allocator-owned and independent of
// the client and its thread. Only the final owner releases the allocation.
unsafe impl Send for OwnedResult {}
impl Drop for OwnedResult {
    fn drop(&mut self) {
        unsafe { gua_testing_result_destroy(self.0.as_ptr()) }
    }
}

#[must_use = "comparisons can succeed with a mismatch, inspect matched or use require_match"]
pub struct Report {
    raw: OwnedResult,
    request_id: u64,
    matched: Option<bool>,
    details: Json,
}
impl fmt::Debug for Report {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Report")
            .field("request_id", &self.request_id)
            .field("matched", &self.matched)
            .finish_non_exhaustive()
    }
}
impl Report {
    fn take(operation: &'static str, raw: *mut gua_testing_result_t) -> Result<Self> {
        let owner = OwnedResult(NonNull::new(raw).ok_or(Error::new(operation, status::INTERNAL))?);
        // SAFETY: the result keeps its NUL-terminated JSON and bytes alive.
        unsafe {
            let code = gua_testing_result_status(raw);
            let request_id = gua_testing_result_request_id(raw);
            let data = gua_testing_result_json(raw);
            let details = if data.is_null() {
                None
            } else {
                serde_json::from_slice(CStr::from_ptr(data).to_bytes()).ok()
            };
            if code != 0 || details.is_none() {
                return Err(Error {
                    operation,
                    code: if code == 0 { status::INTERNAL } else { code },
                    request_id,
                    details: details.unwrap_or(Json::Null),
                });
            }
            let matched = match gua_testing_result_matched(raw) {
                0 => Some(false),
                1 => Some(true),
                _ => None,
            };
            Ok(Self {
                raw: owner,
                request_id,
                details: details.unwrap(),
                matched,
            })
        }
    }
    pub fn request_id(&self) -> u64 {
        self.request_id
    }
    pub fn matched(&self) -> Option<bool> {
        self.matched
    }
    pub fn details(&self) -> &Json {
        &self.details
    }
    pub fn into_json(self) -> Json {
        self.details
    }
    pub fn bytes(&self) -> &[u8] {
        let mut size = 0;
        let data = unsafe { gua_testing_result_bytes(self.raw.0.as_ptr(), &mut size) };
        if data.is_null() || size == 0 {
            return &[];
        }
        // SAFETY: this borrow cannot outlive self and the allocation is immutable.
        unsafe { std::slice::from_raw_parts(data, size) }
    }
    pub fn text(&self) -> Result<&str> {
        std::str::from_utf8(self.bytes()).map_err(|_| Error::invalid("result UTF-8"))
    }
    pub fn require_match(&self) -> Result<()> {
        match self.matched {
            Some(true) => Ok(()),
            Some(false) => Err(Error::new("comparison", status::FAILED).with(self.details.clone())),
            None => Err(Error::invalid("not a comparison")),
        }
    }
}

#[derive(Clone)]
pub struct Wait {
    pub timeout: Duration,
    pub interval: Duration,
    pub cancel: Option<CancelToken>,
}
impl Default for Wait {
    fn default() -> Self {
        Self {
            timeout: Duration::from_secs(1),
            interval: Duration::from_millis(10),
            cancel: None,
        }
    }
}
impl Wait {
    pub fn new(timeout: Duration) -> Self {
        Self {
            timeout,
            ..Self::default()
        }
    }
    pub fn cancelling(mut self, token: &CancelToken) -> Self {
        self.cancel = Some(token.clone());
        self
    }
    fn token(&self) -> *const gua_testing_cancel_t {
        self.cancel.as_ref().map_or(ptr::null(), CancelToken::raw)
    }
    fn options(&self) -> Result<Json> {
        let millis = |d: Duration| {
            i32::try_from(d.as_nanos().div_ceil(1_000_000)).map_err(|_| Error::invalid("duration"))
        };
        if self.interval.is_zero() {
            return Err(Error::invalid("poll interval"));
        }
        Ok(json!({"timeoutMs":millis(self.timeout)?,"pollMs":millis(self.interval)?}))
    }
    fn apply(&self, mut command: Json) -> Result<Json> {
        let object = command.as_object_mut().ok_or(Error::invalid("command"))?;
        if object.contains_key("timeoutMs") || object.contains_key("pollMs") {
            return Err(Error::invalid("use Wait for timeout and interval"));
        }
        object.extend(self.options()?.as_object().unwrap().clone());
        Ok(command)
    }
}

/// Share one time budget across startup, discovery and dependent commands.
pub struct Deadline {
    started: Instant,
    wait: Wait,
}
impl Deadline {
    pub fn new(wait: &Wait) -> Result<Self> {
        let d = Self {
            started: Instant::now(),
            wait: wait.clone(),
        };
        d.remaining()?;
        Ok(d)
    }
    pub fn remaining(&self) -> Result<Wait> {
        if self
            .wait
            .cancel
            .as_ref()
            .is_some_and(CancelToken::is_cancelled)
        {
            return Err(Error::new("deadline", status::CANCELLED));
        }
        let timeout = self.wait.timeout.saturating_sub(self.started.elapsed());
        if timeout.is_zero() {
            return Err(Error::new("deadline", status::TIMEOUT));
        }
        Ok(Wait {
            timeout,
            ..self.wait.clone()
        })
    }
    fn pause(&self) -> Result<()> {
        let w = self.remaining()?;
        thread::sleep(Duration::from_millis(10).min(w.timeout));
        Ok(())
    }
    /// Only read-only startup discovery is retried. No dispatch is retried.
    pub fn connect_loopback(&self, port: u16, required: &[&str]) -> Result<Client> {
        loop {
            let client = Client::loopback(port)?;
            match client.version(required, &self.remaining()?) {
                Ok(_) => return Ok(client),
                Err(e) if e.code == status::DISCONNECTED => self.pause()?,
                Err(e) => return Err(e),
            }
        }
    }
}

struct Handle {
    raw: NonNull<gua_testing_client_t>,
    // Must be dropped AFTER gua_testing_client_destroy.
    _context: Option<Arc<Core>>,
    #[cfg(feature = "network")]
    transport: Option<network::Transport>,
}
// SAFETY: the native client has no thread affinity. A mutex prevents all
// concurrent access and keeps the native handle alive through cancellation.
unsafe impl Send for Handle {}
impl Handle {
    fn interrupt_if_closed(&self) {
        #[cfg(feature = "network")]
        if let Some(transport) = &self.transport
            && unsafe { gua_testing_stream_closed_v1(self.raw.as_ptr()) } != 0
        {
            transport.interrupt();
        }
    }
}
impl Drop for Handle {
    fn drop(&mut self) {
        unsafe { gua_testing_client_destroy(self.raw.as_ptr()) }
    }
}

/// One serialized session. Use one client per independent worker. A concurrent
/// command returns busy instead of silently extending the caller's time budget.
pub struct Client(Arc<Mutex<Handle>>);
impl Client {
    fn from_raw(raw: *mut gua_testing_client_t, context: Option<Arc<Core>>) -> Result<Self> {
        let raw =
            NonNull::new(raw).ok_or(Error::new("create testing client", status::UNSUPPORTED))?;
        Ok(Self(Arc::new(Mutex::new(Handle {
            raw,
            _context: context,
            #[cfg(feature = "network")]
            transport: None,
        }))))
    }
    /// Local clients can outlive the standalone host. A Runtime requires a
    /// real bridge connection to enforce its profile and owner semantics.
    pub fn local(host: &Context) -> Result<Self> {
        check_build()?;
        let owner = host.local_core()?;
        Self::from_raw(
            unsafe { gua_testing_local_v1(owner.0.as_ptr()) },
            Some(owner),
        )
    }
    /// Connect to a development host on 127.0.0.1 on the first command.
    pub fn loopback(port: u16) -> Result<Self> {
        check_build()?;
        if port == 0 {
            return Err(Error::invalid("port"));
        }
        Self::from_raw(unsafe { gua_testing_loopback_v1(port) }, None)
    }
    fn call(
        &self,
        op: &'static str,
        f: impl FnOnce(*mut gua_testing_client_t) -> *mut gua_testing_result_t,
    ) -> Result<Report> {
        let owner = self
            .0
            .try_lock()
            .map_err(|_| Error::new("busy client", status::REJECTED))?;
        let result = Report::take(op, f(owner.raw.as_ptr()));
        owner.interrupt_if_closed();
        result
    }
    /// Use the Testing command schema. Supply timeout and poll interval in Wait.
    pub fn execute(&self, command: Json, wait: &Wait) -> Result<Report> {
        let action = matches!(
            command["op"].as_str(),
            Some("act" | "game_input" | "release_inputs")
        );
        let cmd = cstr(&wait.apply(command)?.to_string())?;
        let result = self.call("execute", |client| unsafe {
            gua_testing_execute_v1(client, cmd.as_ptr(), wait.token())
        })?;
        if action
            && (result.request_id == 0
                || result.details["requestId"] != result.request_id
                || result.details["hostConfirmed"] != true
                || result.details["succeeded"] != true)
        {
            return Err(Error {
                operation: "completion",
                code: status::UNCONFIRMED,
                request_id: result.request_id,
                details: result.details,
            });
        }
        Ok(result)
    }
    pub fn execute_async(&self, command: Json, wait: &Wait) -> Result<Pending> {
        self.background(wait, move |client, wait| client.execute(command, wait))
    }
    fn observe_command(&self, op: &str, wait: &Wait) -> Result<Json> {
        Ok(self.execute(json!({"op":op}), wait)?.into_json())
    }
    pub fn tree(&self, wait: &Wait) -> Result<Json> {
        self.observe_command("tree", wait)
    }
    pub fn tree_v3(&self, wait: &Wait) -> Result<Json> {
        self.observe_command("tree_v3", wait)
    }
    pub fn world(&self, wait: &Wait) -> Result<Json> {
        self.observe_command("world", wait)
    }
    pub fn diagnostics(&self, wait: &Wait) -> Result<Json> {
        self.observe_command("diagnostics", wait)
    }
    pub fn screenshot(&self, wait: &Wait) -> Result<Json> {
        self.observe_command("screenshot", wait)
    }
}
