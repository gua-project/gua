use crate::{Context, Error, Profile, Result, ffi::*, support::*};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(i32)]
pub enum Action {
    Click = 1,
    Focus,
    SetValue,
    SetChecked,
    Select,
    Scroll,
    PressKey,
    Expand,
    Collapse,
}
impl Action {
    pub fn name(self) -> &'static str {
        match self {
            Self::Click => "click",
            Self::Focus => "focus",
            Self::SetValue => "set_value",
            Self::SetChecked => "set_checked",
            Self::Select => "select",
            Self::Scroll => "scroll",
            Self::PressKey => "press_key",
            Self::Expand => "expand",
            Self::Collapse => "collapse",
        }
    }
    pub(crate) fn from_code(n: i32) -> Result<Self> {
        match n {
            1 => Ok(Self::Click),
            2 => Ok(Self::Focus),
            3 => Ok(Self::SetValue),
            4 => Ok(Self::SetChecked),
            5 => Ok(Self::Select),
            6 => Ok(Self::Scroll),
            7 => Ok(Self::PressKey),
            8 => Ok(Self::Expand),
            9 => Ok(Self::Collapse),
            _ => Err(Error::new("action", n)),
        }
    }
}

/// No Debug implementation. Only the host consumer may access sensitive input.
#[derive(Clone, Copy)]
pub enum Gesture<'a> {
    Click,
    Focus,
    SetValue { value: &'a str, sensitive: bool },
    SetChecked(bool),
    Select(&'a str),
    Scroll { x: f32, y: f32, lines: bool },
    PressKey { key: &'a str, modifiers: u32 },
    Expand,
    Collapse,
}
impl Gesture<'_> {
    pub fn action(&self) -> Action {
        match self {
            Self::Click => Action::Click,
            Self::Focus => Action::Focus,
            Self::SetValue { .. } => Action::SetValue,
            Self::SetChecked(_) => Action::SetChecked,
            Self::Select(_) => Action::Select,
            Self::Scroll { .. } => Action::Scroll,
            Self::PressKey { .. } => Action::PressKey,
            Self::Expand => Action::Expand,
            Self::Collapse => Action::Collapse,
        }
    }
}

/// A receipt alone never indicates success.
#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum Cancellation {
    Cancelled,
    InFlight,
    NotFound,
}

#[must_use = "apply the action, then report host completion"]
pub struct ActionRequest<'a> {
    ctx: &'a Context,
    id: u64,
    action: Action,
    node: String,
    sensitive: bool,
    pub value: String,
    pub checked: bool,
    pub key: String,
    pub modifiers: u32,
    pub delta: (f32, f32),
    pub lines: bool,
}
impl ActionRequest<'_> {
    pub fn id(&self) -> u64 {
        self.id
    }
    pub fn action(&self) -> Action {
        self.action
    }
    pub fn node(&self) -> &str {
        &self.node
    }
    pub fn sensitive(&self) -> bool {
        self.sensitive
    }
    pub fn profile(&self) -> Result<Profile> {
        match unsafe {
            host_call!(
                self.ctx,
                gua_get_action_request_observation_profile,
                gua_runtime_get_action_request_observation_profile,
                self.id
            )
        } {
            0 => Ok(Profile::Debug),
            1 => Ok(Profile::Player),
            _ => Err(Error::invalid("request profile")),
        }
    }
    fn finish(&mut self, value: &str, error: i32) -> Result<()> {
        self.ctx.emit_result(
            self.id,
            self.action,
            &self.node,
            value,
            self.sensitive,
            error,
        )?;
        self.id = 0;
        Ok(())
    }
    pub fn succeed(mut self, value: &str) -> Result<()> {
        self.finish(value, 0)
    }
    pub fn fail(mut self, error: i32) -> Result<()> {
        if error == 0 {
            return Err(Error::invalid("host failure code"));
        }
        self.finish("", error)
    }
}
impl Drop for ActionRequest<'_> {
    fn drop(&mut self) {
        if self.id != 0 {
            let _ = self.finish("", GUA_ACTION_ERROR_CANCELLED);
        }
    }
}

#[derive(Debug)]
pub struct ActionEvent {
    pub request_id: u64,
    pub action: Action,
    pub node: String,
    pub value: String,
    pub sensitive: bool,
    pub succeeded: bool,
    pub error: i32,
    pub session_epoch: u64,
    pub frame_sequence: u64,
    pub revision: u64,
}

impl Context {
    pub fn enqueue(&self, target: Option<&str>, gesture: Gesture<'_>) -> Result<u64> {
        self.enqueue_for(self.profile(), target, gesture)
    }
    pub fn enqueue_for(
        &self,
        profile: Profile,
        target: Option<&str>,
        gesture: Gesture<'_>,
    ) -> Result<u64> {
        self.check_profile(profile)?;
        let mut s = Strings::default();
        let mut d = gua_action_request_descriptor_t {
            struct_size: size_of::<gua_action_request_descriptor_t>() as _,
            action: gesture.action() as _,
            node_id: s.optional(target)?,
            ..Default::default()
        };
        match gesture {
            Gesture::Click | Gesture::Focus | Gesture::Expand | Gesture::Collapse => (),
            Gesture::SetValue { value, sensitive } => {
                d.value = s.put(value)?;
                d.sensitive = sensitive.into();
            }
            Gesture::Select(v) => d.value = s.put(v)?,
            Gesture::SetChecked(v) => d.bool_value = v.into(),
            Gesture::Scroll { x, y, lines } => {
                d.delta_x = x;
                d.delta_y = y;
                d.scroll_unit = lines.into();
            }
            Gesture::PressKey { key, modifiers } => {
                d.key = s.put(key)?;
                d.modifiers = modifiers;
            }
        }
        let mut id = 0;
        ok("enqueue", unsafe {
            match self.runtime() {
                None => gua_enqueue_action_for_profile(self.raw(), &d, profile as _, &mut id),
                Some(rt) if profile == Profile::Player => {
                    gua_runtime_enqueue_player_action(rt, &d, &mut id)
                }
                Some(rt) => gua_runtime_enqueue_action(rt, &d, &mut id),
            }
        })?;
        Ok(id)
    }
    pub fn cancel(&self, id: u64) -> Cancellation {
        match unsafe {
            host_call!(
                self,
                gua_cancel_action_request,
                gua_runtime_cancel_action_request,
                id
            )
        } {
            1 => Cancellation::Cancelled,
            -1 => Cancellation::InFlight,
            _ => Cancellation::NotFound,
        }
    }
    pub fn consume(
        &self,
        action: Action,
        target: Option<&str>,
    ) -> Result<Option<ActionRequest<'_>>> {
        let mut d = gua_action_request_t {
            struct_size: size_of::<gua_action_request_t>() as _,
            ..Default::default()
        };
        let mut strings = Strings::default();
        let node = strings.optional(target)?;
        if unsafe {
            host_call!(
                self,
                gua_consume_action_request,
                gua_runtime_consume_action_request,
                action as _,
                node,
                &mut d
            )
        } == 0
        {
            return Ok(None);
        }
        self.decode_request(d, action, target.unwrap_or_default())
    }
    /// Drain the host queue once in order. Stale or unauthorized requests
    /// are completed by the Core before a handler can observe them.
    pub fn consume_next(&self) -> Result<Option<ActionRequest<'_>>> {
        let mut d = gua_action_request_t {
            struct_size: size_of::<gua_action_request_t>() as _,
            ..Default::default()
        };
        let received = unsafe {
            match self.runtime() {
                Some(r) => gua_runtime_consume_next_action_request_v1(r, &mut d),
                // Local consumers cannot attest to a guarded connection's profile.
                None => gua_consume_next_action_request_v1(self.raw(), -1, &mut d),
            }
        };
        if received == 0 {
            return Ok(None);
        }
        let node = fixed(&d.node_id)?;
        self.decode_request(d, Action::from_code(d.action)?, &node)
    }
    fn decode_request(
        &self,
        d: gua_action_request_t,
        action: Action,
        target: &str,
    ) -> Result<Option<ActionRequest<'_>>> {
        let mut request = ActionRequest {
            ctx: self,
            id: d.request_id,
            action,
            node: target.into(),
            sensitive: d.sensitive != 0,
            checked: d.bool_value != 0,
            modifiers: d.modifiers,
            delta: (d.delta_x, d.delta_y),
            lines: d.scroll_unit != 0,
            key: String::new(),
            value: String::new(),
        };
        if request.node != fixed(&d.node_id)? || request.id == 0 || d.action != action as i32 {
            return Err(Error::invalid("malformed or truncated action"));
        }
        request.value = fixed(&d.value)?;
        request.key = fixed(&d.key)?;
        Ok(Some(request))
    }
    fn emit_result(
        &self,
        id: u64,
        action: Action,
        node: &str,
        value: &str,
        sensitive: bool,
        error: i32,
    ) -> Result<()> {
        let node = cstr(node)?;
        let value = cstr(if sensitive { "" } else { value })?;
        let result = gua_action_result_t {
            struct_size: size_of::<gua_action_result_t>() as _,
            request_id: id,
            action: action as _,
            node_id: node.as_ptr(),
            value: value.as_ptr(),
            sensitive: sensitive.into(),
            status: if error == 0 { 1 } else { 2 },
            error_code: error,
        };
        ok("emit action result", unsafe {
            host_call!(
                self,
                gua_emit_action_result,
                gua_runtime_emit_action_result,
                &result
            )
        })
    }
    /// A user gesture observed by the host is not a completion of an automation request.
    pub fn emit_observed(
        &self,
        action: Action,
        node: &str,
        value: &str,
        sensitive: bool,
    ) -> Result<()> {
        self.emit_result(0, action, node, value, sensitive, 0)
    }
    /// Pass Some(receipt) to avoid draining unrelated host events.
    pub fn poll(&self, receipt: Option<u64>) -> Result<Option<ActionEvent>> {
        let mut event = gua_event_v3_t {
            struct_size: size_of::<gua_event_v3_t>() as _,
            base: gua_event_v2_t {
                struct_size: size_of::<gua_event_v2_t>() as _,
                ..Default::default()
            },
            ..Default::default()
        };
        let found = unsafe {
            match receipt {
                Some(0) => return Err(Error::invalid("zero receipt")),
                Some(id) => host_call!(
                    self,
                    gua_poll_event_v3_for_request,
                    gua_runtime_poll_event_v3_for_request,
                    id,
                    &mut event
                ),
                None => host_call!(
                    self,
                    gua_poll_event_v3,
                    gua_runtime_poll_event_v3,
                    &mut event
                ),
            }
        };
        if found == 0 {
            return Ok(None);
        }
        let e = event.base;
        if receipt.is_some_and(|id| id != e.request_id)
            || !matches!(e.status, 1 | 2)
            || (e.status == 1) != (e.error_code == 0)
        {
            return Err(Error::new("invalid event", -8));
        }
        Ok(Some(ActionEvent {
            request_id: e.request_id,
            action: Action::from_code(e.action)?,
            node: fixed(&e.node_id)?,
            value: if e.sensitive == 0 {
                fixed(&e.value)?
            } else {
                String::new()
            },
            sensitive: e.sensitive != 0,
            succeeded: e.status == 1,
            error: e.error_code,
            session_epoch: event.session_epoch,
            frame_sequence: event.frame_sequence,
            revision: event.revision,
        }))
    }
}
