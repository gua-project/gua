use crate::{Json, ffi::*};
use std::{
    ffi::{CString, c_char},
    fmt, ptr,
    sync::OnceLock,
};

pub type Result<T> = std::result::Result<T, Error>;

/// Data from a failed command is available explicitly, never formatted into
/// errors. This keeps sensitive input, keys and arbitrary observations out of logs.
#[derive(Clone)]
pub struct Error {
    pub operation: &'static str,
    pub code: i32,
    pub request_id: u64,
    pub details: Json,
}
impl Error {
    pub(crate) fn new(operation: &'static str, code: i32) -> Self {
        Self {
            operation,
            code,
            request_id: 0,
            details: Json::Null,
        }
    }
    pub(crate) fn invalid(op: &'static str) -> Self {
        Self::new(op, -1)
    }
    pub(crate) fn with(mut self, details: Json) -> Self {
        self.details = details;
        self
    }
}
impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "Gua {} failed (code {}, request {})",
            self.operation, self.code, self.request_id
        )
    }
}
impl fmt::Debug for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, f)
    }
}
impl std::error::Error for Error {}
impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Self {
        Self::new("storage", -10).with(crate::json!({"osError":e.raw_os_error()}))
    }
}
impl From<serde_json::Error> for Error {
    fn from(_: serde_json::Error) -> Self {
        Self::invalid("JSON")
    }
}

pub(crate) fn ok(operation: &'static str, code: i32) -> Result<()> {
    if code == 1 {
        Ok(())
    } else {
        Err(Error::new(operation, code))
    }
}
pub(crate) fn zero(operation: &'static str, code: i32) -> Result<()> {
    if code == 0 {
        Ok(())
    } else {
        Err(Error::new(operation, code))
    }
}
pub(crate) fn cstr(s: &str) -> Result<CString> {
    CString::new(s).map_err(|_| Error::invalid("embedded NUL"))
}
pub(crate) fn text(s: &str) -> Result<gua_value_text_t> {
    Ok(gua_value_text_t {
        data: s.as_ptr().cast(),
        size: count(s.len())?,
    })
}
pub(crate) fn count(n: usize) -> Result<u32> {
    n.try_into().map_err(|_| Error::invalid("length"))
}
pub(crate) fn fixed(s: &[c_char]) -> Result<String> {
    let len = s
        .iter()
        .position(|&c| c == 0)
        .ok_or(Error::invalid("unterminated string"))?;
    // SAFETY: c_char occupies a byte. The view is bounded by the array, not a foreign strlen.
    let bytes = unsafe { std::slice::from_raw_parts(s.as_ptr().cast::<u8>(), len) };
    std::str::from_utf8(bytes)
        .map(str::to_owned)
        .map_err(|_| Error::invalid("UTF-8"))
}

/// All pointers are borrowed only until the single descriptor call returns.
/// Moving a CString in the vector does not move its heap allocation.
#[derive(Default)]
pub(crate) struct Strings(Vec<CString>);
impl Strings {
    pub fn put(&mut self, s: &str) -> Result<*const c_char> {
        let s = cstr(s)?;
        let p = s.as_ptr();
        self.0.push(s);
        Ok(p)
    }
    pub fn optional(&mut self, s: Option<&str>) -> Result<*const c_char> {
        s.map_or(Ok(ptr::null()), |s| self.put(s))
    }
    pub fn list(&mut self, items: &[&str]) -> Result<Vec<*const c_char>> {
        items.iter().map(|item| self.put(item)).collect()
    }
}

/// Copy APIs report capacity including NUL. A newer frame may have grown
/// between calls. Never use this helper for a side-effecting operation.
pub(crate) fn read_optional(mut copy: impl FnMut(*mut c_char, i32) -> i32) -> Result<Option<Json>> {
    let mut size = copy(ptr::null_mut(), 0);
    if size == 0 {
        return Ok(None);
    }
    for _ in 0..16 {
        if size < 2 {
            return Err(Error::new("copy JSON", size));
        }
        let mut bytes = vec![0u8; size as usize];
        let n = copy(bytes.as_mut_ptr().cast(), size);
        if n > size {
            size = n;
            continue;
        }
        if n < 2 || bytes[n as usize - 1] != 0 {
            return Err(Error::new("copy JSON", n));
        }
        return Ok(Some(serde_json::from_slice(&bytes[..n as usize - 1])?));
    }
    Err(Error::new("unstable JSON size", -6))
}
pub(crate) fn read(copy: impl FnMut(*mut c_char, i32) -> i32) -> Result<Json> {
    read_optional(copy)?.ok_or(Error::invalid("unavailable JSON"))
}

pub fn version() -> Result<Json> {
    read(|p, n| unsafe { gua_copy_version_json(p, n) })
}
pub fn build_info() -> Result<Json> {
    read(|p, n| unsafe { gua_copy_build_info_json(p, n) })
}

/// A remote host may have a different patch version. Require the wire and
/// ABI major versions and every capability actually needed by this caller.
pub fn ensure_compatible(version: &Json, required: &[&str]) -> Result<()> {
    let supported = version["capabilities"]
        .as_array()
        .ok_or(Error::invalid("capabilities"))?;
    if version["abiVersion"] != 1
        || version["protocolSchemaVersion"] != "2"
        || !required
            .iter()
            .all(|name| supported.iter().any(|v| v == name))
    {
        return Err(Error::new("unsupported version or capability", -2));
    }
    Ok(())
}

pub(crate) fn check_build() -> Result<()> {
    static CHECK: OnceLock<Result<()>> = OnceLock::new();
    CHECK
        .get_or_init(|| {
            let expected: Json =
                serde_json::from_str(include_str!(concat!(env!("OUT_DIR"), "/identity.json")))?;
            let core = version()?;
            ensure_compatible(&core, &[])?;
            if core["coreVersion"] != env!("CARGO_PKG_VERSION")
                || core["buildId"] != expected["buildId"]
                || build_info()? != expected
                || read(|p, n| unsafe { gua_runtime_copy_build_info_json(p, n) })? != expected
            {
                return Err(Error::new("incompatible Core/Runtime build", -2));
            }
            #[cfg(feature = "testing")]
            if unsafe { gua_testing_abi_version() } != GUA_TESTING_ABI_V1
                || read(|p, n| unsafe { gua_testing_copy_build_info_json(p, n) })? != expected
            {
                return Err(Error::new("incompatible Testing ABI/build", -2));
            }
            Ok(())
        })
        .clone()
}
