use super::*;
use crate::{ActionSelector, Gesture, Input, InputKind, Inputs, Operation, Profile, frame::filter};

/// The UI revision comes from the same Observe snapshot as the epoch,
/// profile and source. Semantic input uses its own Action Map revision.
#[derive(Clone)]
pub struct DispatchGuard {
    source_id: String,
    epoch: u64,
    revision: u64,
    profile: Profile,
    action_map: bool,
}
impl DispatchGuard {
    pub fn ui(snapshot: &Json, profile: Profile) -> Result<Self> {
        let doc = &snapshot["document"];
        if doc["kind"] != "snapshot"
            || doc["schemaVersion"] != 1
            || doc["profile"]
                != match profile {
                    Profile::Debug => "debug",
                    Profile::Player => "player",
                }
        {
            return Err(Error::new("guard observation profile", status::REJECTED));
        }
        let source = doc["sourceId"]
            .as_str()
            .filter(|s| !s.is_empty())
            .ok_or(Error::invalid("Observe source"))?;
        let epoch = doc["sessionEpoch"]
            .as_u64()
            .filter(|e| *e > 0)
            .ok_or(Error::invalid("observation epoch"))?;
        let revision = doc["uiRevision"]
            .as_u64()
            .ok_or(Error::invalid("observation revision"))?;
        Ok(Self {
            source_id: source.to_owned(),
            epoch,
            revision,
            profile,
            action_map: false,
        })
    }
    pub fn observed(snapshot: &Json, tree: &Json, profile: Profile) -> Result<Self> {
        let guard = Self::ui(snapshot, profile)?;
        if tree["sessionEpoch"] != guard.epoch
            || tree["revision"] != guard.revision
            || !tree["nodes"].is_array()
        {
            return Err(Error::new("guard tree mismatch", status::REJECTED));
        }
        Ok(guard)
    }
    pub fn json(&self) -> Json {
        json!({"sourceId":self.source_id,"sessionEpoch":self.epoch,"revision":self.revision,"profile":self.profile as i32})
    }
}

impl Locator {
    pub fn enqueue_guarded<'a>(
        &self,
        client: &'a Client,
        gesture: Gesture<'_>,
        guard: &DispatchGuard,
        wait: &Wait,
    ) -> Result<UiReceipt<'a>> {
        client.enqueue_ui(self.guarded_command(gesture, guard)?, wait)
    }

    pub fn guarded(
        &self,
        client: &Client,
        gesture: Gesture<'_>,
        guard: &DispatchGuard,
        wait: &Wait,
    ) -> Result<Report> {
        client.execute(self.guarded_command(gesture, guard)?, wait)
    }

    fn guarded_command(&self, gesture: Gesture<'_>, guard: &DispatchGuard) -> Result<Json> {
        if guard.action_map {
            return Err(Error::invalid("expected UI guard"));
        }
        let mut command = self.action_command(gesture);
        command["guard"] = guard.json();
        Ok(command)
    }
}

impl Client {
    /// Read the Action Map through this connection and verify its source
    /// against the observed identity. A reset requires a new observation.
    pub fn guarded_inputs(
        &self,
        snapshot: &Json,
        profile: Profile,
        metadata: bool,
        wait: &Wait,
    ) -> Result<(Json, DispatchGuard)> {
        let mut guard = DispatchGuard::ui(snapshot, profile)?;
        let deadline = Deadline::new(wait)?;
        let current = self.observe(&deadline.remaining()?)?;
        let verified = DispatchGuard::ui(&current, profile)?;
        if guard.source_id != verified.source_id || guard.epoch != verified.epoch {
            return Err(Error::new("guard input source mismatch", status::REJECTED));
        }
        let actions = self.input_actions(metadata, &deadline.remaining()?)?;
        if actions["sessionEpoch"] != guard.epoch || !actions["actions"].is_array() {
            return Err(Error::new("guard action map mismatch", status::REJECTED));
        }
        guard.revision = actions["revision"]
            .as_u64()
            .ok_or(Error::invalid("action map revision"))?;
        guard.action_map = true;
        Ok((actions, guard))
    }
    pub fn find_inputs(
        &self,
        selector: &ActionSelector<'_>,
        metadata: bool,
        wait: &Wait,
    ) -> Result<Json> {
        let mut command = json!({"type":if metadata {"find_game_input_actions_v2"}else{"find_game_input_actions"}});
        for (key, value) in [
            ("actionId", selector.id),
            ("query", selector.query),
            ("category", selector.category),
            ("context", selector.context),
        ] {
            if let Some(v) = value {
                command[key] = v.into();
            }
        }
        if let Some(t) = selector.value_type {
            command["valueType"] = (t as i32).into();
        }
        if selector.active.is_some() {
            command["active"] = filter(selector.active).into();
        }
        if let Some(n) = selector.limit {
            command["limit"] = n.into();
        }
        if !selector.tags.is_empty() {
            command["tags"] = json!(selector.tags);
        }
        Ok(self.bridge(command, wait)?.into_json())
    }
    /// Live game input is opt-in on both ends. Held state belongs to this
    /// connection. Use release_inputs before drop to obtain confirmed cleanup.
    pub fn send_input(
        &self,
        input: &Input<'_>,
        allowed: Inputs,
        guard: Option<&DispatchGuard>,
        wait: &Wait,
    ) -> Result<Report> {
        self.execute(input_command(input, allowed, guard)?, wait)
    }
    pub fn release_inputs(&self, wait: &Wait) -> Result<Report> {
        self.execute(json!({"op":"release_inputs"}), wait)
    }
}

/// Build a portable Testing command for either execute or execute_async.
/// Absolute motion uses "viewport_pixels" or "viewport_normalized" as target.
pub fn input_command(
    input: &Input<'_>,
    allowed: Inputs,
    guard: Option<&DispatchGuard>,
) -> Result<Json> {
    use InputKind::*;
    use Operation::*;
    let enabled = match input.kind {
        Semantic => allowed.semantic,
        Keyboard => allowed.keyboard,
        Pointer => allowed.pointer,
        Gamepad => allowed.gamepad,
        Text => allowed.text,
        Cleanup => false,
    };
    if !enabled {
        return Err(Error::new("input permission", status::UNSUPPORTED));
    }
    let (target, confirmed, sensitive) = (input.target, input.confirmed, input.sensitive);
    let lease = if input.lease_ms == 0 {
        5000
    } else {
        input.lease_ms
    };
    let (op, args) = match (input.kind, input.operation) {
        (Semantic, Press) => (
            "press_game_input_action",
            json!({"actionId":target,"confirmed":confirmed}),
        ),
        (Semantic, Set) => (
            "set_game_input_action",
            json!({"actionId":target,"value":input.value,"leaseMs":lease,"sensitive":sensitive,"confirmed":confirmed}),
        ),
        (Semantic, Release) => ("release_game_input_action", json!({"actionId":target})),
        (Keyboard, Press | Down | Up) => (
            match input.operation {
                Press => "press_physical_key",
                Down => "key_down",
                _ => "key_up",
            },
            json!({"code":target,"leaseMs":lease}),
        ),
        (Pointer, Down | Up) => (
            if input.operation == Down {
                "pointer_button_down"
            } else {
                "pointer_button_up"
            },
            json!({"button":target,"leaseMs":lease}),
        ),
        (Pointer, MoveDelta) => (
            "pointer_move",
            json!({"mode":"delta","x":input.x,"y":input.y}),
        ),
        (Pointer, MoveAbsolute) => (
            "pointer_move",
            json!({"mode":"absolute","coordinateSpace":target,"x":input.x,"y":input.y}),
        ),
        (Pointer, Wheel) => (
            "pointer_wheel",
            json!({"wheelUnit":target,"deltaX":input.x,"deltaY":input.y}),
        ),
        (Gamepad, Down | Up) => (
            if input.operation == Down {
                "gamepad_button_down"
            } else {
                "gamepad_button_up"
            },
            json!({"button":target,"gamepadIndex":input.device,"leaseMs":lease}),
        ),
        (Gamepad, Set) => (
            "set_gamepad_axis",
            json!({"axis":target,"value":input.value,"leaseMs":lease,"gamepadIndex":input.device}),
        ),
        (Gamepad, Reset) if guard.is_none() => {
            ("reset_gamepad", json!({"gamepadIndex":input.device}))
        }
        (Text, Set) => (
            "text_input",
            json!({"text":input.value,"sensitive":sensitive}),
        ),
        _ => return Err(Error::invalid("input kind and operation")),
    };
    if sensitive && args.get("sensitive").is_none() {
        return Err(Error::invalid("sensitive input type"));
    }
    let mut command = json!({"op":"game_input","allowGameInput":true,"allowRawInput":input.kind!=Semantic,"operation":op,"arguments":args});
    if let Some(g) = guard {
        if input.kind == Semantic && !g.action_map {
            return Err(Error::invalid("expected semantic input guard"));
        }
        command["guard"] = g.json();
    }
    Ok(command)
}
