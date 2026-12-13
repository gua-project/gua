use crate::{Context, Error, Json, Profile, Result, ffi::*, json, support::*};
use std::ptr::{self, NonNull};

pub struct Catalog(NonNull<gua_enum_catalog_t>);
impl Drop for Catalog {
    fn drop(&mut self) {
        unsafe { gua_enum_catalog_destroy(self.0.as_ptr()) }
    }
}
impl Catalog {
    pub fn parse(source: &str) -> Result<Self> {
        check_build()?;
        let mut out = ptr::null_mut();
        let mut error = gua_value_error_t::default();
        let code = unsafe { gua_enum_catalog_from_json(text(source)?, &mut out, &mut error) };
        value_status(code, &error)?;
        Ok(Self(
            NonNull::new(out).ok_or(Error::invalid("enum catalog"))?,
        ))
    }
    pub fn register(&mut self, name: &str, members: &[&str]) -> Result<()> {
        let entries = members
            .iter()
            .map(|s| text(s))
            .collect::<Result<Vec<_>>>()?;
        let mut error = gua_value_error_t::default();
        let code = unsafe {
            gua_enum_catalog_register(
                self.0.as_ptr(),
                text(name)?,
                entries.as_ptr(),
                count(entries.len())?,
                &mut error,
            )
        };
        value_status(code, &error)
    }
    pub fn json(&self) -> Result<Json> {
        read(|p, n| unsafe { gua_enum_catalog_copy_json(self.0.as_ptr(), p, n) })
    }
}
fn value_status(code: i32, error: &gua_value_error_t) -> Result<()> {
    if code != 0 {
        return Err(Error::new("value", code).with(json!({"path":fixed(&error.path)?})));
    }
    Ok(())
}

/// Immutable tagged Value v1. The original UTF-8 input is validated by Core
/// before any decimal conversion, including for enums and collections.
pub struct Value(NonNull<gua_value_t>);
impl Drop for Value {
    fn drop(&mut self) {
        unsafe { gua_value_destroy(self.0.as_ptr()) }
    }
}
impl Value {
    pub fn parse(source: &str, catalog: Option<&Catalog>) -> Result<Self> {
        check_build()?;
        let mut out = ptr::null_mut();
        let mut error = gua_value_error_t::default();
        let code = unsafe {
            gua_value_from_json(
                text(source)?,
                catalog.map_or(ptr::null(), |c| c.0.as_ptr()),
                &mut out,
                &mut error,
            )
        };
        value_status(code, &error)?;
        Ok(Self(NonNull::new(out).ok_or(Error::invalid("value"))?))
    }
    pub fn integer(i: i64) -> Result<Self> {
        Self::parse(&json!({"type":"integer","value":i}).to_string(), None)
    }
    pub fn json(&self) -> Result<Json> {
        read(|p, n| unsafe { gua_value_copy_json(self.0.as_ptr(), p, n) })
    }
    pub fn catalog(&self) -> Result<Json> {
        read(|p, n| unsafe { gua_value_copy_enum_catalog_json(self.0.as_ptr(), p, n) })
    }
    pub fn equals(&self, other: &Value) -> Result<bool> {
        let mut error = gua_value_error_t::default();
        let mut equal = 0;
        let code =
            unsafe { gua_value_equals(self.0.as_ptr(), other.0.as_ptr(), &mut equal, &mut error) };
        value_status(code, &error)?;
        Ok(equal != 0)
    }
}

pub enum Source<'a> {
    Ui(&'a str),
    Object(&'a str),
    World,
}
pub struct ObserveOwner<'a> {
    ctx: &'a Context,
    id: u64,
}
pub struct Property<'a> {
    ctx: &'a Context,
    id: u64,
}
impl Drop for ObserveOwner<'_> {
    fn drop(&mut self) {
        unsafe { gua_observe_destroy_owner(self.ctx.raw(), self.id) };
    }
}
impl Drop for Property<'_> {
    fn drop(&mut self) {
        unsafe { gua_observe_unregister(self.ctx.raw(), self.id) };
    }
}
impl ObserveOwner<'_> {
    pub fn property(
        &self,
        name: &str,
        allow_player: bool,
        sensitive: bool,
    ) -> Result<Property<'_>> {
        let d = gua_observe_registration_v1_t {
            struct_size: size_of::<gua_observe_registration_v1_t>() as _,
            owner_id: self.id,
            name: text(name)?,
            allow_player: allow_player.into(),
            sensitive: sensitive.into(),
        };
        let mut id = 0;
        zero("observe register", unsafe {
            gua_observe_register_v1(self.ctx.raw(), &d, &mut id)
        })?;
        Ok(Property { ctx: self.ctx, id })
    }
}
impl Property<'_> {
    pub fn notify(&self, value: &Value) -> Result<()> {
        self.send(Some(value), 0, false)
    }
    /// Evaluate on the caller's thread only after checking owner liveness.
    pub fn sample(&self, getter: impl FnOnce() -> Result<Value>) -> Result<()> {
        zero("observe registration", unsafe {
            gua_observe_registration_alive(self.ctx.raw(), self.id)
        })?;
        match getter() {
            Ok(value) => self.notify(&value),
            Err(e) => self.send(
                None,
                if e.operation == "value" && (1..=11).contains(&e.code) {
                    e.code
                } else {
                    100
                },
                false,
            ),
        }
    }
    fn send(&self, value: Option<&Value>, error: i32, stage: bool) -> Result<()> {
        let v = value.map_or(ptr::null(), |v| v.0.as_ptr());
        zero("observe publish", unsafe {
            gua_observe_publish(self.ctx.raw(), self.id, v, error, stage.into())
        })
    }
    pub(crate) fn stage(&self, ctx: &Context, value: &Value) -> Result<()> {
        if !ptr::eq(self.ctx, ctx) {
            return Err(Error::invalid("observe context"));
        }
        self.send(Some(value), 0, true)
    }
}

/// Each cursor has its own snapshot and releases its subscription on Drop.
pub struct Subscription<'a> {
    context: &'a Context,
    profile: Profile,
    id: u64,
    client: u64,
    transport: bool,
    pub initial: Json,
}
impl Drop for Subscription<'_> {
    fn drop(&mut self) {
        unsafe {
            if let Some(r) = self.context.runtime() {
                if self.client != 0 {
                    gua_runtime_release_observe_client(r, self.client);
                }
            } else if self.id != 0 {
                gua_observe_unsubscribe(self.context.raw(), self.id);
            }
        }
    }
}
struct Observation(*mut gua_observe_result_t);
impl Drop for Observation {
    fn drop(&mut self) {
        unsafe { gua_observe_result_destroy(self.0) }
    }
}

impl<'a> Subscription<'a> {
    fn open(context: &'a Context, profile: Profile, transport: bool) -> Result<Self> {
        context.check_profile(profile)?;
        let mut s = Self {
            context,
            profile,
            id: 0,
            client: 0,
            initial: Json::Null,
            transport,
        };
        if let Some(r) = context.runtime() {
            s.client = unsafe { gua_runtime_create_observe_client(r, profile as _) };
            if s.client == 0 {
                return Err(Error::new("observe client", -2));
            }
        }
        Ok(s)
    }
    fn command(&mut self, command: i32) -> Result<Json> {
        let mut out = Observation(ptr::null_mut());
        let mut sub = 0;
        let code = unsafe {
            match self.context.runtime() {
                Some(r) => gua_runtime_observe_command(
                    r,
                    self.client,
                    command,
                    self.id,
                    &mut sub,
                    &mut out.0,
                ),
                None => match command {
                    1 => gua_observe_snapshot(self.context.raw(), self.profile as _, &mut out.0),
                    2 => gua_observe_subscribe(
                        self.context.raw(),
                        self.profile as _,
                        &mut sub,
                        &mut out.0,
                    ),
                    _ => gua_observe_poll(self.context.raw(), self.id, &mut out.0),
                },
            }
        };
        zero("observe", code)?;
        if command == 2 {
            self.id = sub;
        }
        read(|p, n| unsafe {
            if self.transport {
                gua_observe_result_copy_transport_json(out.0, p, n)
            } else {
                gua_observe_result_copy_json(out.0, p, n)
            }
        })
    }
    pub fn poll(&mut self) -> Result<Json> {
        self.command(3)
    }
}

impl Context {
    pub fn observe_owner(&self, source: Source<'_>) -> Result<ObserveOwner<'_>> {
        let (kind, name) = match source {
            Source::Ui(id) => (1, id),
            Source::Object(id) => (2, id),
            Source::World => (3, ""),
        };
        let mut id = 0;
        zero("observe owner", unsafe {
            gua_observe_create_owner(self.raw(), kind, text(name)?, &mut id)
        })?;
        Ok(ObserveOwner { ctx: self, id })
    }
    pub fn observe_limits(&self, events: u32, bytes: u64) -> Result<()> {
        zero("observe limits", unsafe {
            gua_observe_set_limits(self.raw(), events, bytes)
        })
    }
    pub fn observations(&self, profile: Profile, transport: bool) -> Result<Json> {
        Subscription::open(self, profile, transport)?.command(1)
    }
    pub fn subscribe(&self, profile: Profile, transport: bool) -> Result<Subscription<'_>> {
        let mut s = Subscription::open(self, profile, transport)?;
        s.initial = s.command(2)?;
        Ok(s)
    }
    pub fn lint(&self, world: bool) -> Result<Json> {
        let profile = self.profile();
        let options = gua_semantic_lint_options_v1_t {
            struct_size: size_of::<gua_semantic_lint_options_v1_t>() as _,
            observation_profile: profile as _,
            include_world: world.into(),
        };
        let mut report = Lint(ptr::null_mut());
        zero("semantic lint", unsafe {
            gua_semantic_lint_analyze(self.raw(), &options, &mut report.0)
        })?;
        report.json()
    }
}
struct Lint(*mut gua_semantic_lint_report_t);
impl Drop for Lint {
    fn drop(&mut self) {
        unsafe { gua_semantic_lint_report_destroy(self.0) }
    }
}
impl Lint {
    fn json(&self) -> Result<Json> {
        read(|p, n| unsafe { gua_semantic_lint_report_copy_json(self.0, p, n) })
    }
}
pub fn lint_snapshots(ui: &str, world: Option<&str>, profile: Profile) -> Result<Json> {
    check_build()?;
    let mut strings = Strings::default();
    let mut report = Lint(ptr::null_mut());
    zero("lint snapshots", unsafe {
        gua_semantic_lint_analyze_snapshots(
            strings.put(ui)?,
            strings.optional(world)?,
            profile as _,
            &mut report.0,
        )
    })?;
    report.json()
}
