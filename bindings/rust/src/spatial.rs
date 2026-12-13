//! Read-only Spatial r1. The native scheduler owns admission, authorization,
//! deadlines and result correlation. Neither documents nor clients grant access.
use crate::{Error, Json, Result, Runtime, ffi::*, json, support::*};
use std::ptr::{self, NonNull};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(i32)]
pub enum DocumentType {
    Request = 1,
    Result,
    Provider,
    HostResult,
    Batch,
    BatchResult,
    Registration,
    Owner,
    Boundary,
    Execution,
    Advertisement,
}
pub struct Document(NonNull<gua_spatial_document_t>);
impl Drop for Document {
    fn drop(&mut self) {
        unsafe { gua_spatial_destroy(self.0.as_ptr()) }
    }
}
fn check(f: impl FnOnce(*mut gua_spatial_error_t) -> i32) -> Result<()> {
    let mut e = gua_spatial_error_t::default();
    let code = f(&mut e);
    if code == 0 {
        Ok(())
    } else {
        Err(Error::new("spatial", code).with(json!({"path":fixed(&e.path)?})))
    }
}
fn document(
    f: impl FnOnce(*mut *mut gua_spatial_document_t, *mut gua_spatial_error_t) -> i32,
) -> Result<Document> {
    let mut d = ptr::null_mut();
    check(|e| f(&mut d, e))?;
    Document::owned(d)
}
fn optional<T>(value: Result<T>) -> Result<Option<T>> {
    match value {
        Err(e) if i64::from(e.code) == i64::from(GUA_SPATIAL_NOT_READY) => Ok(None),
        other => other.map(Some),
    }
}
impl Document {
    fn owned(d: *mut gua_spatial_document_t) -> Result<Self> {
        NonNull::new(d)
            .map(Self)
            .ok_or(Error::invalid("missing spatial document"))
    }
    fn raw(&self) -> *mut gua_spatial_document_t {
        self.0.as_ptr()
    }
    pub fn parse(kind: DocumentType, source: &str) -> Result<Self> {
        check_build()?;
        let options = gua_spatial_parse_options_v1_t {
            struct_size: size_of::<gua_spatial_parse_options_v1_t>() as _,
            document_type: kind as _,
        };
        let s = text(source)?;
        document(|out, e| unsafe { gua_spatial_from_json(&options, s, out, e) })
    }
    pub fn json(&self) -> Result<Json> {
        read(|p, n| unsafe { gua_spatial_copy_json(self.raw(), p, n) })
    }
    pub fn check_request(&self, provider: &Document) -> Result<()> {
        check(|e| unsafe { gua_spatial_check_request(self.raw(), provider.raw(), e) })
    }
    pub fn check_result(&self, result: &Document) -> Result<()> {
        check(|e| unsafe { gua_spatial_check_result(self.raw(), result.raw(), e) })
    }
}

pub struct SpatialLimits {
    pub providers: u32,
    pub owners: u32,
    pub queue: u32,
    pub queries: u32,
    pub hits: u32,
    pub query_ms: f64,
    pub batch_ms: f64,
}
impl Default for SpatialLimits {
    fn default() -> Self {
        Self {
            providers: 2,
            owners: 8,
            queue: 64,
            queries: 64,
            hits: 32,
            query_ms: 1000.,
            batch_ms: 1000.,
        }
    }
}
pub struct SpatialHost(NonNull<gua_spatial_host_t>);
impl Drop for SpatialHost {
    fn drop(&mut self) {
        unsafe { gua_spatial_host_destroy(self.0.as_ptr()) }
    }
}
impl SpatialHost {
    fn raw(&self) -> *mut gua_spatial_host_t {
        self.0.as_ptr()
    }
    pub fn new(clock_id: &str, limits: SpatialLimits) -> Result<Self> {
        check_build()?;
        let options = gua_spatial_host_options_v1_t {
            struct_size: size_of::<gua_spatial_host_options_v1_t>() as _,
            max_providers: limits.providers,
            max_owners: limits.owners,
            max_queue_depth: limits.queue,
            max_queries_per_batch: limits.queries,
            max_hits_per_query: limits.hits,
            query_deadline_ms: limits.query_ms,
            max_batch_work_ms: limits.batch_ms,
        };
        let mut host = ptr::null_mut();
        let clock = text(clock_id)?;
        check(|e| unsafe { gua_spatial_host_create(&options, clock, &mut host, e) })?;
        Ok(Self(
            NonNull::new(host).ok_or(Error::invalid("spatial host"))?,
        ))
    }
    pub fn register(&self, registration: &Document) -> Result<u64> {
        let mut id = 0;
        check(|e| unsafe {
            gua_spatial_host_register(self.raw(), registration.raw(), &mut id, e)
        })?;
        Ok(id)
    }
    pub fn unregister(&self, provider: u64) -> Result<()> {
        check(|e| unsafe { gua_spatial_host_unregister(self.raw(), provider, e) })
    }
    pub fn open(&self, grants: &Document) -> Result<SpatialOwner<'_>> {
        let mut id = 0;
        check(|e| unsafe { gua_spatial_host_open_owner(self.raw(), grants.raw(), &mut id, e) })?;
        Ok(SpatialOwner { host: self, id })
    }
    /// Call only in an engine-safe physics read interval. The lease must end
    /// before mutating the physics scene, including on errors.
    pub fn begin(&self, provider: u64, boundary: &Document) -> Result<Option<SpatialLease<'_>>> {
        let mut id = 0;
        optional(
            check(|e| unsafe {
                gua_spatial_host_begin(self.raw(), provider, boundary.raw(), &mut id, e)
            })
            .map(|()| SpatialLease { host: self, id }),
        )
    }
}

pub struct SpatialLease<'a> {
    host: &'a SpatialHost,
    id: u64,
}
impl Drop for SpatialLease<'_> {
    fn drop(&mut self) {
        if self.id != 0 {
            let _ = self.finish();
        }
    }
}
impl SpatialLease<'_> {
    pub fn take(&mut self) -> Result<Option<Document>> {
        optional(document(|out, e| unsafe {
            gua_spatial_host_take(self.host.raw(), self.id, out, e)
        }))
    }
    pub fn check_bounds(&mut self, min: [f64; 3], max: [f64; 3]) -> Result<bool> {
        let [min_x, min_y, min_z] = min;
        let [max_x, max_y, max_z] = max;
        let bounds = gua_spatial_engine_bounds_v1_t {
            struct_size: size_of::<gua_spatial_engine_bounds_v1_t>() as _,
            min_x,
            min_y,
            min_z,
            max_x,
            max_y,
            max_z,
        };
        let mut complete = 0;
        check(|e| unsafe {
            gua_spatial_host_check_engine_bounds(
                self.host.raw(),
                self.id,
                &bounds,
                &mut complete,
                e,
            )
        })?;
        Ok(complete != 0)
    }
    pub fn complete(&mut self, execution: &Document) -> Result<()> {
        check(|e| unsafe {
            gua_spatial_host_complete(self.host.raw(), self.id, execution.raw(), e)
        })
    }
    fn finish(&mut self) -> Result<()> {
        let id = std::mem::take(&mut self.id);
        check(|e| unsafe { gua_spatial_host_end(self.host.raw(), id, e) })
    }
    pub fn end(mut self) -> Result<()> {
        self.finish()
    }
}
pub struct SpatialOwner<'a> {
    host: &'a SpatialHost,
    id: u64,
}
impl Drop for SpatialOwner<'_> {
    fn drop(&mut self) {
        let _ = check(|e| unsafe { gua_spatial_host_close_owner(self.host.raw(), self.id, e) });
    }
}
impl SpatialOwner<'_> {
    pub fn set_grants(&self, grants: &Document) -> Result<()> {
        check(|e| unsafe { gua_spatial_host_set_owner(self.host.raw(), self.id, grants.raw(), e) })
    }
    pub fn describe(&self, provider: u64) -> Result<Document> {
        document(|out, e| unsafe {
            gua_spatial_host_describe(self.host.raw(), self.id, provider, out, e)
        })
    }
    pub fn enqueue(&self, batch: &Document) -> Result<()> {
        check(|e| unsafe { gua_spatial_host_enqueue(self.host.raw(), self.id, batch.raw(), e) })
    }
    pub fn cancel(&self, batch_id: u64) -> Result<()> {
        check(|e| unsafe { gua_spatial_host_cancel(self.host.raw(), self.id, batch_id, e) })
    }
    pub fn poll(&self, batch_id: u64) -> Result<Option<Document>> {
        optional(document(|out, e| unsafe {
            gua_spatial_host_poll(self.host.raw(), self.id, batch_id, out, e)
        }))
    }
}

pub struct SpatialClient<'a> {
    runtime: &'a Runtime,
    id: u64,
}
impl Drop for SpatialClient<'_> {
    fn drop(&mut self) {
        unsafe { gua_runtime_release_spatial_client(self.runtime.rt(), self.id) }
    }
}
impl SpatialClient<'_> {
    fn command(&self, op: i32, batch: Option<&Document>, id: u64) -> Result<Option<Document>> {
        let mut out = ptr::null_mut();
        zero("spatial client", unsafe {
            gua_runtime_spatial_command(
                self.runtime.rt(),
                self.id,
                op,
                batch.map_or(ptr::null(), |b| b.raw()),
                id,
                &mut out,
            )
        })?;
        Ok(NonNull::new(out).map(Document))
    }
    pub fn describe(&self) -> Result<Document> {
        self.command(1, None, 0)?
            .ok_or(Error::invalid("missing provider"))
    }
    pub fn enqueue(&self, batch: &Document) -> Result<()> {
        self.command(2, Some(batch), 0).map(|_| ())
    }
    pub fn poll(&self, id: u64) -> Result<Option<Document>> {
        optional(
            self.command(3, None, id)
                .and_then(|d| d.ok_or(Error::invalid("missing spatial result"))),
        )
    }
    pub fn cancel(&self, id: u64) -> Result<()> {
        self.command(4, None, id).map(|_| ())
    }
}

impl Runtime {
    pub fn bind_spatial(&self, host: &SpatialHost, provider: u64, grants: &Document) -> Result<()> {
        // Native Runtime retains its own scheduler reference and copies grants.
        zero("bind spatial", unsafe {
            gua_runtime_bind_spatial(self.rt(), host.raw(), provider, grants.raw())
        })
    }
    pub fn disable_spatial(&self) -> Result<()> {
        zero("disable spatial", unsafe {
            gua_runtime_bind_spatial(self.rt(), ptr::null_mut(), 0, ptr::null())
        })
    }
    pub fn spatial_client(&self) -> Result<SpatialClient<'_>> {
        let id = unsafe { gua_runtime_create_spatial_client(self.rt()) };
        if id == 0 {
            return Err(Error::new("spatial unavailable", -2));
        }
        Ok(SpatialClient { runtime: self, id })
    }
}
