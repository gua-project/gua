use crate::{Context, Error, Json, Profile, Result, Runtime, ffi::*, frame::filter, support::*};

#[repr(i32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ValueType {
    Button = 1,
    Axis,
    Vector2,
    Text,
}
#[repr(i32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InputKind {
    Semantic = 1,
    Keyboard,
    Pointer,
    Gamepad,
    Text,
    Cleanup,
}
#[repr(i32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Operation {
    Press = 1,
    Set,
    Release,
    Down,
    Up,
    MoveAbsolute,
    MoveDelta,
    Wheel,
    Reset,
    ReleaseAll,
}

impl TryFrom<i32> for InputKind {
    type Error = Error;
    fn try_from(value: i32) -> Result<Self> {
        Ok(match value {
            1 => InputKind::Semantic,
            2 => InputKind::Keyboard,
            3 => InputKind::Pointer,
            4 => InputKind::Gamepad,
            5 => InputKind::Text,
            6 => InputKind::Cleanup,
            _ => return Err(Error::invalid("input kind")),
        })
    }
}
impl TryFrom<i32> for Operation {
    type Error = Error;
    fn try_from(value: i32) -> Result<Self> {
        Ok(match value {
            1 => Operation::Press,
            2 => Operation::Set,
            3 => Operation::Release,
            4 => Operation::Down,
            5 => Operation::Up,
            6 => Operation::MoveAbsolute,
            7 => Operation::MoveDelta,
            8 => Operation::Wheel,
            9 => Operation::Reset,
            10 => Operation::ReleaseAll,
            _ => return Err(Error::invalid("input operation")),
        })
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Inputs {
    pub semantic: bool,
    pub keyboard: bool,
    pub pointer: bool,
    pub gamepad: bool,
    pub text: bool,
}
impl Inputs {
    fn mask(self) -> u32 {
        self.semantic as u32
            | (self.keyboard as u32) << 1
            | (self.pointer as u32) << 2
            | (self.gamepad as u32) << 3
            | (self.text as u32) << 4
    }
}

pub struct GameAction<'a> {
    pub id: &'a str,
    pub description: &'a str,
    pub value_type: ValueType,
    pub range: Option<(f64, f64)>,
    pub holdable: bool,
    pub active: bool,
    pub bindings: &'a [&'a str],
    pub risk: &'a str,
    pub requires_confirmation: bool,
    pub category: Option<&'a str>,
    pub aliases: &'a [&'a str],
    pub tags: &'a [&'a str],
    pub private: bool,
    pub value_schema: Option<&'a Json>,
    pub examples: Option<&'a Json>,
}
impl<'a> GameAction<'a> {
    pub fn new(id: &'a str, value_type: ValueType) -> Self {
        Self {
            id,
            value_type,
            description: "",
            range: None,
            holdable: false,
            active: true,
            bindings: &[],
            risk: "safe",
            requires_confirmation: false,
            category: None,
            aliases: &[],
            tags: &[],
            private: false,
            value_schema: None,
            examples: None,
        }
    }
    fn register(&self, ctx: &Context) -> Result<()> {
        let mut strings = Strings::default();
        let tags = strings.list(self.tags)?;
        let aliases = strings.list(self.aliases)?;
        let (minimum, maximum) = self.range.unwrap_or_default();
        let action = gua_game_input_action_descriptor_v3_t {
            struct_size: size_of::<gua_game_input_action_descriptor_v3_t>() as _,
            base: gua_game_input_action_descriptor_v2_t {
                struct_size: size_of::<gua_game_input_action_descriptor_v2_t>() as _,
                base: gua_game_input_action_descriptor_v1_t {
                    struct_size: size_of::<gua_game_input_action_descriptor_v1_t>() as _,
                    id: strings.put(self.id)?,
                    description: strings.put(self.description)?,
                    value_type: self.value_type as _,
                    minimum,
                    maximum,
                    has_range: self.range.is_some().into(),
                    holdable: self.holdable.into(),
                    active: self.active.into(),
                    bindings_json: strings.put(&serde_json::to_string(self.bindings)?)?,
                    risk: strings.put(self.risk)?,
                    requires_confirmation: self.requires_confirmation.into(),
                },
                category: strings.optional(self.category)?,
                agent_exposure: self.private.into(),
                aliases: aliases.as_ptr(),
                alias_count: count(aliases.len())?,
                tags: tags.as_ptr(),
                tag_count: count(tags.len())?,
            },
            value_schema_json: strings
                .optional(self.value_schema.map(Json::to_string).as_deref())?,
            examples_json: strings.optional(self.examples.map(Json::to_string).as_deref())?,
        };
        ok("register game action", unsafe {
            host_call!(
                ctx,
                gua_register_game_input_action_v3,
                gua_runtime_register_game_input_action_v3,
                &action
            )
        })
    }
}
#[derive(Default)]
pub struct ActionSelector<'a> {
    pub id: Option<&'a str>,
    pub query: Option<&'a str>,
    pub value_type: Option<ValueType>,
    pub active: Option<bool>,
    pub context: Option<&'a str>,
    pub category: Option<&'a str>,
    pub tags: &'a [&'a str],
    pub limit: Option<u32>,
}

pub struct Input<'a> {
    pub kind: InputKind,
    pub operation: Operation,
    pub target: &'a str,
    pub value: Json,
    pub lease_ms: u32,
    pub x: f64,
    pub y: f64,
    pub device: i32,
    pub sensitive: bool,
    pub confirmed: bool,
}
impl<'a> Input<'a> {
    pub fn new(kind: InputKind, operation: Operation, target: &'a str) -> Self {
        Self {
            kind,
            operation,
            target,
            value: Json::Null,
            lease_ms: 0,
            x: 0.,
            y: 0.,
            device: 0,
            sensitive: false,
            confirmed: false,
        }
    }
    fn descriptor(
        &self,
        owner: u64,
        strings: &mut Strings,
    ) -> Result<gua_game_input_request_descriptor_v2_t> {
        Ok(gua_game_input_request_descriptor_v2_t {
            struct_size: size_of::<gua_game_input_request_descriptor_v2_t>() as _,
            owner_id: owner,
            kind: self.kind as _,
            operation: self.operation as _,
            target: strings.put(self.target)?,
            value_json: strings.put(&self.value.to_string())?,
            x: self.x,
            y: self.y,
            lease_ms: self.lease_ms,
            device_index: self.device,
            sensitive: self.sensitive.into(),
            confirmed: self.confirmed.into(),
        })
    }
}

#[derive(Clone, Copy)]
pub struct Guard {
    pub epoch: u64,
    pub revision: u64,
}

/// An input session owns only its own holds. Dropping it queues neutralization.
/// Continue pumping the host through cleanup and any late completions.
pub struct InputSession<'a> {
    runtime: &'a Runtime,
    owner: u64,
    profile: Profile,
}
impl Drop for InputSession<'_> {
    fn drop(&mut self) {
        unsafe { gua_runtime_release_game_input_owner(self.runtime.rt(), self.owner) };
    }
}
impl InputSession<'_> {
    pub fn owner(&self) -> u64 {
        self.owner
    }
    pub fn send(&self, input: &Input<'_>, guard: Option<Guard>) -> Result<u64> {
        self.send_checked(input, guard, || Ok(()))
    }
    pub(crate) fn send_checked(
        &self,
        input: &Input<'_>,
        guard: Option<Guard>,
        boundary: impl FnOnce() -> Result<()>,
    ) -> Result<u64> {
        let mut strings = Strings::default();
        let desc = input.descriptor(self.owner, &mut strings)?;
        let mut id = 0;
        let rt = self.runtime.rt();
        boundary()?;
        let code = unsafe {
            match guard {
                None => gua_runtime_enqueue_game_input_for_profile_v2(
                    rt,
                    &desc,
                    self.profile as _,
                    &mut id,
                ),
                Some(g) => gua_runtime_enqueue_game_input_guarded_v2(
                    rt,
                    &desc,
                    self.profile as _,
                    g.epoch,
                    g.revision,
                    &mut id,
                ),
            }
        };
        ok("enqueue input", code)?;
        if id == 0 {
            return Err(Error::new("missing input ID", -8));
        }
        Ok(id)
    }
    /// Atomic owner-lifetime epoch and lease-expiration evidence.
    pub fn health(&self) -> Result<(u64, bool)> {
        let (mut epoch, mut expired) = (0, 0);
        ok("input owner health", unsafe {
            gua_runtime_get_game_input_owner_health(
                self.runtime.rt(),
                self.owner,
                &mut epoch,
                &mut expired,
            )
        })?;
        Ok((epoch, expired != 0))
    }
    pub fn state(&self) -> Result<Json> {
        read(|p, n| unsafe {
            gua_runtime_copy_game_input_state_json(self.runtime.rt(), self.owner, p, n)
        })
    }
    /// Completed results are acknowledged once by the native full-buffer copy.
    pub fn poll(&self, id: u64) -> Result<Option<Json>> {
        let result = read(|p, n| unsafe {
            gua_runtime_copy_game_input_result_json(self.runtime.rt(), self.owner, id, p, n)
        })?;
        if result["completed"] == false {
            return Ok(None);
        }
        if result["completed"] != true
            || result["requestId"] != id
            || !result["succeeded"].is_boolean()
            || !result["errorCode"].is_i64()
            || (result["succeeded"] == true && result["errorCode"] != 0)
        {
            return Err(Error::new("invalid input completion", -8));
        }
        Ok(Some(result))
    }
}

#[must_use = "inject or neutralize this input, then report the outcome"]
pub struct InputRequest<'a> {
    context: &'a Context,
    id: u64,
    pub owner: u64,
    pub kind: InputKind,
    pub operation: Operation,
    pub target: String,
    pub value: Json,
    pub x: f64,
    pub y: f64,
    pub lease_ms: u32,
    pub device: i32,
    pub sensitive: bool,
}
impl InputRequest<'_> {
    pub fn id(&self) -> u64 {
        self.id
    }
    fn finish(&mut self, error: i32) -> Result<()> {
        let id = std::mem::take(&mut self.id);
        ok("complete input", unsafe {
            host_call!(
                self.context,
                gua_complete_game_input_request,
                gua_runtime_complete_game_input_request,
                id,
                (error == 0).into(),
                error
            )
        })
    }
    pub fn succeed(mut self) -> Result<()> {
        self.finish(0)
    }
    pub fn fail(mut self, error: i32) -> Result<()> {
        if error == 0 {
            return Err(Error::invalid("input failure code"));
        }
        self.finish(error)
    }
}
impl Drop for InputRequest<'_> {
    fn drop(&mut self) {
        if self.id != 0 {
            let _ = self.finish(-1);
        }
    }
}

impl Runtime {
    /// Register the host's synchronous shutdown cleanup before advertising
    /// capabilities. Player remains denied until allow_player_inputs is called.
    pub fn enable_inputs(
        &mut self,
        inputs: Inputs,
        shutdown: impl FnOnce() + 'static,
    ) -> Result<()> {
        if self.shutdown.is_some() {
            return Err(Error::invalid("input pump already enabled"));
        }
        self.shutdown = Some(Box::new(shutdown));
        unsafe { gua_runtime_set_game_input_capabilities(self.rt(), inputs.mask()) }
        Ok(())
    }
    pub fn allow_player_inputs(&self, inputs: Inputs) {
        unsafe { gua_runtime_set_player_game_input_capabilities(self.rt(), inputs.mask()) }
    }
    pub fn inputs(&self, profile: Profile) -> Result<Inputs> {
        self.check_profile(profile)?;
        let bits = unsafe { gua_runtime_get_game_input_capabilities(self.rt(), profile as _) };
        Ok(Inputs {
            semantic: bits & 1 != 0,
            keyboard: bits & 2 != 0,
            pointer: bits & 4 != 0,
            gamepad: bits & 8 != 0,
            text: bits & 16 != 0,
        })
    }
    pub fn input_session(&self, profile: Profile) -> Result<InputSession<'_>> {
        self.check_profile(profile)?;
        let owner = unsafe { gua_runtime_create_game_input_owner(self.rt()) };
        if owner == 0 {
            return Err(Error::new("input owner", -11));
        }
        Ok(InputSession {
            runtime: self,
            owner,
            profile,
        })
    }
    pub fn validate_input(&self, input: &Input<'_>, profile: Profile, guard: Guard) -> Result<()> {
        self.check_profile(profile)?;
        let mut strings = Strings::default();
        let d = input.descriptor(0, &mut strings)?;
        ok("validate input", unsafe {
            gua_runtime_validate_game_input_guarded_v2(
                self.rt(),
                &d,
                profile as _,
                guard.epoch,
                guard.revision,
            )
        })
    }
}

impl Context {
    pub fn publish_actions(&self, context: &str, actions: &[GameAction<'_>]) -> Result<()> {
        let context = cstr(context)?;
        ok("begin action map", unsafe {
            host_call!(
                self,
                gua_begin_game_input_frame,
                gua_runtime_begin_game_input_frame,
                context.as_ptr()
            )
        })?;
        for action in actions {
            if let Err(error) = action.register(self) {
                unsafe {
                    host_call!(
                        self,
                        gua_abort_game_input_frame,
                        gua_runtime_abort_game_input_frame
                    )
                };
                return Err(error);
            }
        }
        ok("end action map", unsafe {
            host_call!(
                self,
                gua_end_game_input_frame,
                gua_runtime_end_game_input_frame
            )
        })
    }
    pub fn actions(&self, profile: Profile) -> Result<Json> {
        self.check_profile(profile)?;
        read_optional(|p, n| unsafe {
            host_call!(
                self,
                gua_copy_game_input_actions_json_v2,
                gua_runtime_copy_game_input_actions_json_v2,
                profile as _,
                p,
                n
            )
        })?
        .ok_or(Error::new("action map unavailable", -2))
    }
    pub fn find_actions(&self, selector: &ActionSelector<'_>, profile: Profile) -> Result<Json> {
        self.check_profile(profile)?;
        let mut s = Strings::default();
        let tags = s.list(selector.tags)?;
        let d = gua_game_input_action_selector_v1_t {
            struct_size: size_of::<gua_game_input_action_selector_v1_t>() as _,
            id: s.optional(selector.id)?,
            query: s.optional(selector.query)?,
            context: s.optional(selector.context)?,
            category: s.optional(selector.category)?,
            active: filter(selector.active),
            value_type: selector.value_type.map_or(0, |t| t as i32),
            tags: tags.as_ptr(),
            tag_count: count(tags.len())?,
            limit: selector.limit.unwrap_or(20),
        };
        let result = read_optional(|p, n| unsafe {
            host_call!(
                self,
                gua_query_game_input_actions_json_v2,
                gua_runtime_query_game_input_actions_json_v2,
                &d,
                profile as _,
                p,
                n
            )
        })?
        .ok_or(Error::new("action search unavailable", -2))?;
        if result["actions"].as_array().is_none() {
            return Err(Error::invalid("action search").with(result));
        }
        Ok(result)
    }
    /// Returns the number of expired holds. Zero is the usual idle frame.
    pub fn tick_leases(&self, unscaled_ms: f64) -> Result<u32> {
        if !unscaled_ms.is_finite() || unscaled_ms < 0.0 {
            return Err(Error::invalid("lease elapsed time"));
        }
        let count = unsafe {
            host_call!(
                self,
                gua_tick_game_input_leases,
                gua_runtime_tick_game_input_leases,
                unscaled_ms
            )
        };
        count
            .try_into()
            .map_err(|_| Error::new("tick input leases", count))
    }
    pub fn consume_input(&self) -> Result<Option<InputRequest<'_>>> {
        let mut d = gua_game_input_request_v1_t {
            struct_size: size_of::<gua_game_input_request_v1_t>() as _,
            ..Default::default()
        };
        if unsafe {
            host_call!(
                self,
                gua_consume_game_input_request,
                gua_runtime_consume_game_input_request,
                &mut d
            )
        } == 0
        {
            return Ok(None);
        }
        let mut r = InputRequest {
            context: self,
            id: d.request_id,
            owner: d.owner_id,
            kind: InputKind::Cleanup,
            operation: Operation::ReleaseAll,
            target: String::new(),
            value: Json::Null,
            x: d.x,
            y: d.y,
            lease_ms: d.lease_ms,
            device: d.device_index,
            sensitive: d.sensitive != 0,
        };
        r.kind = d.kind.try_into()?;
        r.operation = d.operation.try_into()?;
        r.target = fixed(&d.target)?;
        let value = fixed(&d.value_json)?;
        if !value.is_empty() {
            r.value = serde_json::from_str(&value)?;
        }
        Ok(Some(r))
    }
}
