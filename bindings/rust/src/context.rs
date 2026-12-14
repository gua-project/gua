use crate::{Error, Json, Result, ffi::*, json, support::*};
use std::{ops::Deref, ptr::NonNull, sync::Arc};

/// Dispatch through the runtime wrappers whenever a bridge or Player profile
/// can exist. In particular, never read a Runtime's borrowed Core as Debug.
macro_rules! host_call {
    ($ctx:expr, $core:ident, $runtime:ident $(, $arg:expr)* $(,)?) => {
        match $ctx.runtime() {
            Some(r) => $runtime(r, $($arg),*),
            None => $core($ctx.raw(), $($arg),*),
        }
    }
}

pub(crate) struct Core(pub NonNull<gua_context_t>);
// SAFETY: gua_context_t serializes host and client calls with its own mutex.
// Only the private native Testing client takes an additional strong reference.
// The sole Rust publishing interface (Context) stays on the host thread.
unsafe impl Send for Core {}
unsafe impl Sync for Core {}
impl Drop for Core {
    fn drop(&mut self) {
        unsafe { gua_destroy_context(self.0.as_ptr()) }
    }
}

enum Owner {
    Local(Arc<Core>),
    Runtime(NonNull<gua_runtime_t>),
}

/// Thread-affine host. A new Context is local, with no network listener.
/// Both Runtime and Context expose the same host frame and action methods.
pub struct Context(Owner);

/// Owns the native runtime and its server. Shutdown neutralizes the adapter
/// before destroying the runtime. No Rust callback crosses the ABI.
pub struct Runtime {
    context: Context,
    pub(crate) shutdown: Option<Box<dyn FnOnce()>>,
}

impl Deref for Runtime {
    type Target = Context;
    fn deref(&self) -> &Context {
        &self.context
    }
}
impl Drop for Runtime {
    fn drop(&mut self) {
        self.stop_bridge();
        if let Some(cleanup) = self.shutdown.take() {
            // Do not abort on a second panic during game-loop unwinding.
            if std::thread::panicking() {
                let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(cleanup));
            } else {
                cleanup();
            }
        }
    }
}
impl Drop for Context {
    fn drop(&mut self) {
        if let Some(r) = self.runtime() {
            unsafe { gua_runtime_destroy(r) }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(i32)]
pub enum Profile {
    Debug = 0,
    Player = 1,
}

#[derive(Debug, Clone, Copy)]
pub struct Reset {
    pub flags: u32,
    pub strict: bool,
    /// Zero selects the current epoch only for a local host.
    pub expected_epoch: u64,
}
impl Default for Reset {
    fn default() -> Self {
        Self {
            flags: GUA_RESET_DEFAULT_V3 as _,
            strict: true,
            expected_epoch: 0,
        }
    }
}
impl Reset {
    pub const NODES: u32 = 1;
    pub const REQUESTS: u32 = 2;
    pub const EVENTS: u32 = 4;
    pub const HISTORY: u32 = 8;
    pub const LOGS: u32 = 16;
    pub const SCREENSHOT: u32 = 32;
    pub const CLOCK: u32 = 64;
    pub const WORLD: u32 = 128;
    pub const ALL: u32 = 255;
}

impl Context {
    pub fn new() -> Result<Self> {
        check_build()?;
        let raw = NonNull::new(unsafe { gua_create_context() })
            .ok_or(Error::new("create context", -11))?;
        Ok(Self(Owner::Local(Arc::new(Core(raw)))))
    }
    pub(crate) fn runtime(&self) -> Option<*mut gua_runtime_t> {
        match &self.0 {
            Owner::Runtime(rt) => Some(rt.as_ptr()),
            _ => None,
        }
    }
    pub(crate) fn raw(&self) -> *mut gua_context_t {
        match &self.0 {
            Owner::Local(ctx) => ctx.0.as_ptr(),
            Owner::Runtime(rt) => unsafe { gua_runtime_borrow_context(rt.as_ptr()) },
        }
    }
    #[cfg(feature = "testing")]
    pub(crate) fn local_core(&self) -> Result<Arc<Core>> {
        match &self.0 {
            Owner::Local(ctx) => Ok(ctx.clone()),
            // Local Testing assumes a trusted standalone Debug Core. It must
            // never bypass Runtime's profile, capabilities or owner lifecycle.
            Owner::Runtime(_) => Err(Error::new("use the runtime bridge", -2)),
        }
    }
    pub fn profile(&self) -> Profile {
        match self.runtime() {
            Some(r) if unsafe { gua_runtime_get_observation_profile(r) } != 0 => Profile::Player,
            _ => Profile::Debug,
        }
    }
    pub(crate) fn check_profile(&self, profile: Profile) -> Result<()> {
        if self.profile() == Profile::Player && profile == Profile::Debug {
            return Err(Error::new("profile exceeds host ceiling", -2));
        }
        Ok(())
    }
    pub fn tree(&self) -> Result<Json> {
        read(|p, n| unsafe {
            host_call!(
                self,
                gua_copy_ui_tree_json,
                gua_runtime_copy_ui_tree_json,
                p,
                n
            )
        })
    }
    pub fn tree_v3(&self) -> Result<Json> {
        read(|p, n| unsafe {
            host_call!(
                self,
                gua_copy_ui_tree_v3_json,
                gua_runtime_copy_ui_tree_v3_json,
                p,
                n
            )
        })
    }
    pub fn player_tree_v3(&self) -> Result<Json> {
        read(|p, n| unsafe {
            match self.runtime() {
                Some(r) => gua_runtime_copy_player_ui_tree_v3_json(r, p, n),
                None => gua_copy_ui_tree_v3_json_for_profile(self.raw(), 1, p, n),
            }
        })
    }
    pub fn player_tree(&self) -> Result<Json> {
        read(|p, n| unsafe {
            match self.runtime() {
                Some(r) => gua_runtime_copy_player_ui_tree_json(r, p, n),
                None => gua_copy_ui_tree_json_for_profile(self.raw(), 1, p, n),
            }
        })
    }
    pub fn version(&self) -> Result<Json> {
        match self.runtime() {
            Some(r) => read(|p, n| unsafe { gua_runtime_copy_version_json(r, p, n) }),
            None => version(),
        }
    }
    pub(crate) fn raw_status(&self) -> Result<gua_context_status_t> {
        let mut s = gua_context_status_t {
            struct_size: size_of::<gua_context_status_t>() as _,
            ..Default::default()
        };
        ok("context status", unsafe {
            host_call!(
                self,
                gua_get_context_status,
                gua_runtime_get_context_status,
                &mut s
            )
        })?;
        Ok(s)
    }
    pub fn status(&self) -> Result<Json> {
        let s = self.raw_status()?;
        Ok(json!({
            "sessionEpoch":s.session_epoch,"frameSequence":s.frame_sequence,"revision":s.revision,
            "nodeCount":s.node_count,"pendingRequestCount":s.pending_request_count,
            "inFlightRequestCount":s.in_flight_request_count,"unconsumedEventCount":s.unconsumed_event_count,
            "firstPendingAction":s.first_pending_action,"firstPendingNodeId":fixed(&s.first_pending_node_id)?,
            "firstEventAction":s.first_event_action,"firstEventNodeId":fixed(&s.first_event_node_id)?,
            "logCount":s.log_count,"hasScreenshot":s.has_screenshot!=0,
            "worldFrameSequence":s.world_frame_sequence,"worldRevision":s.world_revision,"worldObjectCount":s.world_object_count
        }))
    }
    pub fn reset(&self, options: Reset) -> Result<Json> {
        let options = gua_reset_options_t {
            struct_size: size_of::<gua_reset_options_t>() as _,
            flags: options.flags,
            flags_version: GUA_RESET_FLAGS_VERSION_CURRENT as _,
            strict: options.strict.into(),
            expected_session_epoch: options.expected_epoch,
        };
        let mut r = gua_reset_report_t {
            struct_size: size_of::<gua_reset_report_t>() as _,
            ..Default::default()
        };
        let code = unsafe {
            host_call!(
                self,
                gua_reset_context,
                gua_runtime_reset_context,
                &options,
                &mut r
            )
        };
        let report = json!({
            "previousSessionEpoch":r.previous_session_epoch,"sessionEpoch":r.session_epoch,
            "pendingRequestCount":r.pending_request_count,"inFlightRequestCount":r.in_flight_request_count,
            "unconsumedEventCount":r.unconsumed_event_count,"discardedNodeCount":r.discarded_node_count,
            "discardedPendingRequestCount":r.discarded_pending_request_count,
            "discardedInFlightRequestCount":r.discarded_in_flight_request_count,
            "discardedEventCount":r.discarded_event_count,"discardedLogCount":r.discarded_log_count,
            "discardedScreenshot":r.discarded_screenshot!=0,"discardedWorldObjectCount":r.discarded_world_object_count,
            "firstPendingAction":r.first_pending_action,"firstPendingNodeId":fixed(&r.first_pending_node_id)?,
            "firstEventAction":r.first_event_action,"firstEventNodeId":fixed(&r.first_event_node_id)?
        });
        if code != 1 {
            return Err(Error::new("reset", code).with(report));
        }
        Ok(report)
    }
    pub fn log(&self, level: LogLevel, message: &str) -> Result<()> {
        let message = cstr(message)?;
        unsafe {
            host_call!(
                self,
                gua_add_log,
                gua_runtime_add_log,
                level as i32,
                message.as_ptr()
            )
        };
        Ok(())
    }
    pub fn logs(&self) -> Result<Json> {
        read(|p, n| unsafe {
            host_call!(self, gua_copy_logs_json, gua_runtime_copy_logs_json, p, n)
        })
    }
    pub fn configure_diagnostics(&self, limit: u32, environment: &Json) -> Result<()> {
        let env = cstr(&environment.to_string())?;
        unsafe {
            ok(
                "diagnostics environment",
                host_call!(
                    self,
                    gua_set_diagnostics_environment_json,
                    gua_runtime_set_diagnostics_environment_json,
                    env.as_ptr()
                ),
            )?;
            ok(
                "history limit",
                host_call!(
                    self,
                    gua_set_diagnostics_history_limit,
                    gua_runtime_set_diagnostics_history_limit,
                    limit
                ),
            )
        }
    }
    pub fn diagnostics(&self) -> Result<Json> {
        read(|p, n| unsafe {
            host_call!(
                self,
                gua_copy_diagnostics_json,
                gua_runtime_copy_diagnostics_json,
                p,
                n
            )
        })
    }
    pub fn set_screenshot(&self, data_uri: &str, width: i32, height: i32) -> Result<()> {
        let data = cstr(data_uri)?;
        unsafe {
            host_call!(
                self,
                gua_set_screenshot,
                gua_runtime_set_screenshot,
                data.as_ptr(),
                width,
                height
            )
        };
        Ok(())
    }
    pub fn screenshot(&self) -> Result<Json> {
        read(|p, n| unsafe {
            host_call!(
                self,
                gua_copy_screenshot_json,
                gua_runtime_copy_screenshot_json,
                p,
                n
            )
        })
    }
}

#[repr(i32)]
pub enum LogLevel {
    Trace,
    Debug,
    Info,
    Warn,
    Error,
}

pub enum Screenshot<'a> {
    Image {
        data_uri: &'a str,
        width: i32,
        height: i32,
    },
    Headless,
    RenderingDisabled,
    Unsupported,
}

pub struct ScreenshotRequest<'a> {
    runtime: &'a Runtime,
    pub request_id: u64,
    pub session_epoch: u64,
    pub after_frame: u64,
}
impl ScreenshotRequest<'_> {
    pub fn complete(self, image: Screenshot<'_>) -> Result<()> {
        let (result, data, w, h) = match image {
            Screenshot::Image {
                data_uri,
                width,
                height,
            } => (1, data_uri, width, height),
            Screenshot::Headless => (-1, "", 0, 0),
            Screenshot::RenderingDisabled => (-2, "", 0, 0),
            Screenshot::Unsupported => (-3, "", 0, 0),
        };
        let data = cstr(data)?;
        ok("complete screenshot", unsafe {
            gua_runtime_complete_screenshot_request(
                self.runtime.rt(),
                self.request_id,
                result,
                data.as_ptr(),
                w,
                h,
            )
        })
    }
}

/// Groups that a runtime adapter can publish and dispatch. Each group also
/// enables the explicit v3 snapshot. Local contexts can always read v3.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u32)]
pub enum UiFeature {
    TreeV3 = GUA_UI_FEATURE_TREE_V3 as u32,
    TreeItems = GUA_UI_FEATURE_TREE_ITEMS as u32,
    PopupMenu = GUA_UI_FEATURE_POPUP_MENU as u32,
    Dialog = GUA_UI_FEATURE_DIALOG as u32,
}

impl Runtime {
    /// Advertise only the controls implemented by this host.
    pub fn enable_ui_features(&self, features: &[UiFeature]) -> Result<()> {
        let mask = features
            .iter()
            .fold(0, |mask, feature| mask | *feature as u32);
        ok("enable UI features", unsafe {
            gua_runtime_enable_composite_ui_v1(self.rt(), mask)
        })
    }

    pub fn new() -> Result<Self> {
        check_build()?;
        let rt = NonNull::new(unsafe { gua_runtime_create() })
            .ok_or(Error::new("create runtime", -11))?;
        let host = Self {
            context: Context(Owner::Runtime(rt)),
            shutdown: None,
        };
        let version = host.version()?;
        ensure_compatible(&version, &[])?;
        if version["runtimeVersion"] != env!("CARGO_PKG_VERSION") {
            return Err(Error::new("runtime version", -2));
        }
        Ok(host)
    }
    pub(crate) fn rt(&self) -> *mut gua_runtime_t {
        self.context.runtime().expect("runtime invariant")
    }
    pub fn set_profile(&self, profile: Profile) -> Result<()> {
        ok("set profile", unsafe {
            gua_runtime_set_observation_profile(self.rt(), profile as _)
        })
    }
    pub fn allow_player_screenshots(&self, allow: bool) -> Result<()> {
        ok("player screenshot permission", unsafe {
            gua_runtime_set_player_screenshot_enabled(self.rt(), allow.into())
        })
    }
    pub fn adapter_version(&self, name: &str, version: &str) -> Result<()> {
        let (name, version) = (cstr(name)?, cstr(version)?);
        unsafe { gua_runtime_set_adapter_version(self.rt(), name.as_ptr(), version.as_ptr()) };
        Ok(())
    }
    /// Only listens on 127.0.0.1. No environment-based network opt-in.
    pub fn start_bridge(&self, port: u16) -> Result<()> {
        if port == 0 {
            return Err(Error::invalid("port"));
        }
        ok("start bridge", unsafe {
            gua_runtime_start_inspector_bridge(self.rt(), port.into())
        })
    }
    /// An explicit, host-owned Network listener. Without TLS use only on a
    /// trusted isolated network. Both PEM files are required for TLS.
    pub fn start_network(
        &self,
        bind: std::net::Ipv4Addr,
        port: u16,
        key: &str,
        tls: Option<(&str, &str)>,
    ) -> Result<()> {
        let mut strings = Strings::default();
        let config = gua_runtime_bridge_options_t {
            size: size_of::<gua_runtime_bridge_options_t>() as _,
            access_mode: GUA_BRIDGE_NETWORK as _,
            port: port.into(),
            bind_ipv4: bind.octets(),
            network_key: strings.put(key)?,
            certificate_chain_file: strings.optional(tls.map(|v| v.0))?,
            private_key_file: strings.optional(tls.map(|v| v.1))?,
        };
        ok("start network", unsafe {
            gua_runtime_start_inspector_bridge_with_options(self.rt(), &config)
        })
    }
    pub fn bridge_running(&self) -> bool {
        unsafe { gua_runtime_inspector_bridge_running(self.rt()) != 0 }
    }
    pub fn stop_bridge(&self) {
        unsafe { gua_runtime_stop_inspector_bridge(self.rt()) }
    }
    pub fn request_screenshot(&self, after_frame: u64) -> Result<u64> {
        let mut id = 0;
        ok("request screenshot", unsafe {
            gua_runtime_enqueue_screenshot_request(self.rt(), after_frame, &mut id)
        })?;
        Ok(id)
    }
    pub fn consume_screenshot(&self) -> Option<ScreenshotRequest<'_>> {
        let mut req = gua_screenshot_request_t {
            struct_size: size_of::<gua_screenshot_request_t>() as _,
            ..Default::default()
        };
        (unsafe { gua_runtime_consume_screenshot_request(self.rt(), &mut req) } == 1).then_some(
            ScreenshotRequest {
                runtime: self,
                request_id: req.request_id,
                session_epoch: req.session_epoch,
                after_frame: req.after_frame_sequence,
            },
        )
    }
    pub fn poll_screenshot(&self, id: u64) -> Result<Option<Json>> {
        read_optional(|p, n| unsafe {
            gua_runtime_poll_screenshot_result_json(self.rt(), id, p, n)
        })
    }
    pub fn cancel_screenshot(&self, id: u64) -> bool {
        unsafe { gua_runtime_cancel_screenshot_request(self.rt(), id) == 1 }
    }
}
