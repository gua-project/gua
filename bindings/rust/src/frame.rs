use crate::{Action, Context, Error, Json, Profile, Property, Result, Value, ffi::*, support::*};
use std::{
    collections::{BTreeMap, HashSet},
    ptr,
};

/// Flat World state or a Player field replacement. Integer input is checked
/// before crossing the World ABI's binary64 boundary.
#[derive(Clone, Copy, Default)]
pub enum Scalar<'a> {
    #[default]
    Null,
    String(&'a str),
    Bool(bool),
    Integer(i64),
    Unsigned(u64),
    Number(f64),
}
impl From<bool> for Scalar<'_> {
    fn from(v: bool) -> Self {
        Self::Bool(v)
    }
}
impl<'a> From<&'a str> for Scalar<'a> {
    fn from(v: &'a str) -> Self {
        Self::String(v)
    }
}
impl Scalar<'_> {
    pub(crate) fn descriptor(
        &self,
        key: &str,
        strings: &mut Strings,
    ) -> Result<gua_world_state_value_v1_t> {
        let mut v = gua_world_state_value_v1_t {
            struct_size: size_of::<gua_world_state_value_v1_t>() as _,
            key: strings.put(key)?,
            ..Default::default()
        };
        match *self {
            Self::Null => (),
            Self::String(s) => {
                v.type_ = 1;
                v.string_value = strings.put(s)?;
            }
            Self::Bool(b) => {
                v.type_ = 3;
                v.bool_value = b.into();
            }
            n => {
                v.type_ = 2;
                v.number_value = match n {
                    Self::Integer(i) if (i as f64) as i128 == i as i128 => i as f64,
                    Self::Unsigned(i) if (i as f64) as u128 == i as u128 => i as f64,
                    Self::Number(x) if x.is_finite() => x,
                    _ => return Err(Error::invalid("finite, exactly representable World number")),
                };
            }
        }
        Ok(v)
    }
}

#[derive(Clone, Copy)]
pub enum Field<'a> {
    Keep,
    Omit,
    Redact,
    Replace(Scalar<'a>),
    Quantize(f64),
}

#[derive(Clone, Copy, Default)]
pub struct Policy<'a> {
    pub private: bool,
    pub allowed_actions: Option<&'a [Action]>,
    pub rules: &'a [(&'a str, Field<'a>)],
}
impl Policy<'_> {
    fn encode(
        &self,
        strings: &mut Strings,
        rules: &mut Vec<gua_agent_field_rule_v1_t>,
    ) -> Result<gua_agent_policy_v1_t> {
        for &(path, field) in self.rules {
            let mut r = gua_agent_field_rule_v1_t {
                struct_size: size_of::<gua_agent_field_rule_v1_t>() as _,
                path: strings.put(path)?,
                ..Default::default()
            };
            r.mode = match field {
                Field::Keep => 0,
                Field::Omit => 1,
                Field::Redact => 2,
                Field::Replace(value) => {
                    let v = value.descriptor("", strings)?;
                    r.replacement_type = v.type_;
                    r.string_value = v.string_value;
                    r.number_value = v.number_value;
                    r.bool_value = v.bool_value;
                    3
                }
                Field::Quantize(x) => {
                    r.quantum = x;
                    4
                }
            };
            rules.push(r);
        }
        Ok(gua_agent_policy_v1_t {
            struct_size: size_of::<gua_agent_policy_v1_t>() as _,
            exposure: self.private.into(),
            has_allowed_actions: self.allowed_actions.is_some().into(),
            allowed_actions: self
                .allowed_actions
                .unwrap_or_default()
                .iter()
                .fold(0, |mask, a| mask | 1 << (*a as u32)),
            field_rules: rules.as_ptr(),
            field_rule_count: count(rules.len())?,
        })
    }
}

/// Unknown optional state is omitted. Some(false) and Some(0) are observations.
/// Bounds are physical viewport pixels in x, y, width, height order.
pub struct Node<'a> {
    pub id: &'a str,
    pub role: &'a str,
    pub label: &'a str,
    pub parent: Option<&'a str>,
    pub text: Option<&'a str>,
    pub value: Option<&'a str>,
    pub bounds: [f32; 4],
    pub visible: bool,
    pub enabled: bool,
    pub focused: Option<bool>,
    pub hovered: Option<bool>,
    pub pressed: Option<bool>,
    pub checked: Option<bool>,
    pub selected: Option<bool>,
    pub caret: Option<i64>,
    pub selection: Option<(i64, i64)>,
    pub scroll: Option<(f64, f64)>,
    pub scroll_max: Option<(f64, f64)>,
    pub range_value: Option<f64>,
    pub range_min: Option<f64>,
    pub range_max: Option<f64>,
    pub selected_index: Option<i64>,
    pub policy: Policy<'a>,
}
/// Optional v5 binding. Keep a nonzero lifetime for the same model object
/// across publications, and change it when replacing that object or handler.
/// None uses the role preset. An explicit empty slice is read-only.
pub struct BoundNode<'a> {
    pub node: Node<'a>,
    pub lifetime: u64,
    pub expanded: Option<bool>,
    pub modal: Option<bool>,
    pub actions: Option<&'a [Action]>,
    pub bounds_unknown: bool,
}

impl<'a> Node<'a> {
    pub fn bind(self, lifetime: u64) -> BoundNode<'a> {
        BoundNode {
            node: self,
            lifetime,
            expanded: None,
            modal: None,
            actions: None,
            bounds_unknown: false,
        }
    }
    pub fn new(id: &'a str, role: &'a str, label: &'a str) -> Self {
        Self {
            id,
            role,
            label,
            parent: None,
            text: None,
            value: None,
            bounds: [0.; 4],
            visible: true,
            enabled: true,
            focused: None,
            hovered: None,
            pressed: None,
            checked: None,
            selected: None,
            caret: None,
            selection: None,
            scroll: None,
            scroll_max: None,
            range_value: None,
            range_min: None,
            range_max: None,
            selected_index: None,
            policy: Policy::default(),
        }
    }
    pub fn button(id: &'a str, label: &'a str) -> Self {
        Self::new(id, "button", label)
    }
    pub fn text(id: &'a str, text: &'a str) -> Self {
        Self {
            text: Some(text),
            ..Self::new(id, "text", text)
        }
    }
    fn register(&self, ctx: &Context, binding: Option<&BoundNode<'_>>) -> Result<()> {
        let mut strings = Strings::default();
        let mut rules = Vec::new();
        let [x, y, w, h] = self.bounds;
        let (scroll_x, scroll_y) = self.scroll.unwrap_or_default();
        let (scroll_max_x, scroll_max_y) = self.scroll_max.unwrap_or_default();
        let (selection_start, selection_end) = self.selection.unwrap_or_default();
        if !self.bounds.into_iter().all(f32::is_finite)
            || ![
                scroll_x,
                scroll_y,
                scroll_max_x,
                scroll_max_y,
                self.range_value.unwrap_or_default(),
                self.range_min.unwrap_or_default(),
                self.range_max.unwrap_or_default(),
            ]
            .into_iter()
            .all(f64::is_finite)
        {
            return Err(Error::invalid("non-finite UI state"));
        }
        let mut known_mask = 0u64;
        macro_rules! known {
            ($($field:ident => $flag:ident),+) => {
                $(if self.$field.is_some() { known_mask |= $flag as u64; })+
            };
        }
        known!(parent=>GUA_NODE_KNOWN_PARENT_ID, text=>GUA_NODE_KNOWN_TEXT, value=>GUA_NODE_KNOWN_VALUE,
            focused=>GUA_NODE_KNOWN_FOCUSED, hovered=>GUA_NODE_KNOWN_HOVERED, pressed=>GUA_NODE_KNOWN_PRESSED,
            checked=>GUA_NODE_KNOWN_CHECKED, selected=>GUA_NODE_KNOWN_SELECTED, caret=>GUA_NODE_KNOWN_CARET_POSITION,
            selection=>GUA_NODE_KNOWN_SELECTION, scroll=>GUA_NODE_KNOWN_SCROLL, scroll_max=>GUA_NODE_KNOWN_SCROLL_MAX,
            range_value=>GUA_NODE_KNOWN_RANGE_VALUE, range_min=>GUA_NODE_KNOWN_RANGE_MIN,
            range_max=>GUA_NODE_KNOWN_RANGE_MAX, selected_index=>GUA_NODE_KNOWN_SELECTED_INDEX);
        if let Some(b) = binding {
            if b.expanded.is_some() {
                known_mask |= GUA_NODE_KNOWN_EXPANDED as u64;
            }
            if b.modal.is_some() {
                known_mask |= GUA_NODE_KNOWN_MODAL as u64;
            }
        }
        let base = gua_node_descriptor_v2_t {
            struct_size: size_of::<gua_node_descriptor_v2_t>() as _,
            known_mask,
            id: strings.put(self.id)?,
            role: strings.put(self.role)?,
            label: strings.put(self.label)?,
            parent_id: strings.optional(self.parent)?,
            text: strings.optional(self.text)?,
            value: strings.optional(self.value)?,
            bounds: gua_bounds_t { x, y, w, h },
            visible: self.visible.into(),
            enabled: self.enabled.into(),
            focused: self.focused.unwrap_or_default().into(),
            hovered: self.hovered.unwrap_or_default().into(),
            pressed: self.pressed.unwrap_or_default().into(),
            checked: self.checked.unwrap_or_default().into(),
            selected: self.selected.unwrap_or_default().into(),
        };
        let descriptor = gua_node_descriptor_v4_t {
            struct_size: size_of::<gua_node_descriptor_v4_t>() as _,
            base: gua_node_descriptor_v3_t {
                struct_size: size_of::<gua_node_descriptor_v3_t>() as _,
                base,
                caret_position: self.caret.unwrap_or_default(),
                selection_start,
                selection_end,
                scroll_x,
                scroll_y,
                scroll_max_x,
                scroll_max_y,
                range_value: self.range_value.unwrap_or_default(),
                range_min: self.range_min.unwrap_or_default(),
                range_max: self.range_max.unwrap_or_default(),
                selected_index: self.selected_index.unwrap_or_default(),
            },
            agent_policy: self.policy.encode(&mut strings, &mut rules)?,
        };
        if let Some(b) = binding {
            let mut mask = unsafe { gua_ui_action_preset_v1(base.role, known_mask) };
            if let Some(actions) = b.actions {
                let actions: Vec<i32> = actions.iter().map(|a| *a as i32).collect();
                ok("compose UI actions", unsafe {
                    gua_compose_ui_actions_v1(
                        base.role,
                        known_mask,
                        actions.as_ptr(),
                        count(actions.len())?,
                        &mut mask,
                    )
                })?;
            }
            let extended = gua_node_descriptor_v5_t {
                struct_size: size_of::<gua_node_descriptor_v5_t>() as _,
                base: descriptor,
                action_mask: mask,
                lifetime: b.lifetime,
                expanded: b.expanded.unwrap_or_default().into(),
                modal: b.modal.unwrap_or_default().into(),
                bounds_unknown: b.bounds_unknown.into(),
            };
            return ok("register bound UI node", unsafe {
                host_call!(
                    ctx,
                    gua_register_node_v5,
                    gua_runtime_register_node_v5,
                    &extended
                )
            });
        }
        ok("register UI node", unsafe {
            host_call!(
                ctx,
                gua_register_node_v4,
                gua_runtime_register_node_v4,
                &descriptor
            )
        })
    }
}

/// Only explicitly published objects appear in World. They grant no actions.
pub struct WorldObject<'a> {
    pub id: &'a str,
    pub kind: &'a str,
    pub label: &'a str,
    pub parent: Option<&'a str>,
    pub description: Option<&'a str>,
    pub domain: Option<&'a str>,
    pub ui_node: Option<&'a str>,
    pub position: [f64; 3],
    pub is_2d: bool,
    pub visible_to_player: bool,
    pub active: bool,
    pub tags: &'a [&'a str],
    pub state: BTreeMap<&'a str, Scalar<'a>>,
    pub policy: Policy<'a>,
}
impl<'a> WorldObject<'a> {
    pub fn new(id: &'a str, kind: &'a str, position: [f64; 3]) -> Self {
        Self {
            id,
            kind,
            label: "",
            position,
            parent: None,
            description: None,
            domain: None,
            ui_node: None,
            is_2d: false,
            visible_to_player: false,
            active: true,
            tags: &[],
            state: BTreeMap::new(),
            policy: Policy::default(),
        }
    }
    fn register(&self, ctx: &Context) -> Result<()> {
        let mut strings = Strings::default();
        let mut rules = Vec::new();
        let tags = strings.list(self.tags)?;
        let state = self
            .state
            .iter()
            .map(|(k, v)| v.descriptor(k, &mut strings))
            .collect::<Result<Vec<_>>>()?;
        let [position_x, position_y, position_z] = self.position;
        let descriptor = gua_world_object_descriptor_v2_t {
            struct_size: size_of::<gua_world_object_descriptor_v2_t>() as _,
            base: gua_world_object_descriptor_v1_t {
                struct_size: size_of::<gua_world_object_descriptor_v1_t>() as _,
                id: strings.put(self.id)?,
                kind: strings.put(self.kind)?,
                label: strings.put(self.label)?,
                parent_id: strings.optional(self.parent)?,
                description: strings.optional(self.description)?,
                domain_id: strings.optional(self.domain)?,
                related_ui_node_id: strings.optional(self.ui_node)?,
                position_x,
                position_y,
                position_z,
                space: if self.is_2d { 1 } else { 2 },
                visible_to_player: self.visible_to_player.into(),
                active: self.active.into(),
                agent_exposure: self.policy.private.into(),
                tags: tags.as_ptr(),
                tag_count: count(tags.len())?,
                state_values: state.as_ptr(),
                state_value_count: count(state.len())?,
            },
            agent_policy: self.policy.encode(&mut strings, &mut rules)?,
        };
        ok("register World object", unsafe {
            host_call!(
                ctx,
                gua_register_world_object_v2,
                gua_runtime_register_world_object_v2,
                &descriptor
            )
        })
    }
}

#[derive(Clone, Copy)]
pub enum Match<'a> {
    Exact(&'a str),
    Contains(&'a str),
    Regex(&'a str),
}
fn criterion(
    s: Option<Match<'_>>,
    strings: &mut Strings,
) -> Result<(*const std::ffi::c_char, i32)> {
    Ok(match s {
        None => (ptr::null(), 0),
        Some(Match::Exact(v)) => (strings.put(v)?, 0),
        Some(Match::Contains(v)) => (strings.put(v)?, 1),
        Some(Match::Regex(v)) => (strings.put(v)?, 2),
    })
}
pub(crate) fn filter(b: Option<bool>) -> i32 {
    b.map_or(0, |b| if b { 2 } else { 1 })
}

#[derive(Default)]
pub struct Selector<'a> {
    pub id: Option<Match<'a>>,
    pub role: Option<Match<'a>>,
    pub name: Option<Match<'a>>,
    pub text: Option<Match<'a>>,
    pub parent: Option<&'a str>,
    pub direct_child: bool,
    pub visible: Option<bool>,
    pub enabled: Option<bool>,
}

#[derive(Default)]
pub struct WorldSelector<'a> {
    pub id: Option<Match<'a>>,
    pub kind: Option<Match<'a>>,
    pub label: Option<Match<'a>>,
    pub tag: Option<Match<'a>>,
    pub parent: Option<&'a str>,
    pub direct_child: bool,
    pub visible_to_player: Option<bool>,
    pub active: Option<bool>,
    pub state: Option<(&'a str, Scalar<'a>)>,
    pub near: Option<(&'a str, f64)>,
    pub limit: Option<std::num::NonZeroU32>,
}

pub(crate) fn query_result(result: Json) -> Result<Json> {
    if result["valid"] != true {
        return Err(Error::new(
            "query",
            if result["error"] == "unsupported" {
                -2
            } else {
                -1
            },
        )
        .with(result));
    }
    Ok(result)
}
impl Context {
    /// Only a fully constructed frame is committed. On conversion failure
    /// the next begin_frame replaces the private staging frame.
    pub fn publish(&self, screen: &str, nodes: &[Node<'_>]) -> Result<()> {
        self.publish_with(screen, nodes, &[])
    }
    pub fn publish_with(
        &self,
        screen: &str,
        nodes: &[Node<'_>],
        observations: &[(&Property<'_>, &Value)],
    ) -> Result<()> {
        self.publish_frame(screen, nodes.iter().map(|n| (n, None)), observations)
    }
    /// Publish one extended frame. A Runtime must first enable_ui_features.
    pub fn publish_bound(
        &self,
        screen: &str,
        nodes: &[BoundNode<'_>],
        observations: &[(&Property<'_>, &Value)],
    ) -> Result<()> {
        self.publish_frame(
            screen,
            nodes.iter().map(|b| (&b.node, Some(b))),
            observations,
        )
    }
    fn publish_frame<'a, 'b: 'a>(
        &self,
        screen: &str,
        nodes: impl Iterator<Item = (&'a Node<'b>, Option<&'a BoundNode<'b>>)> + Clone,
        observations: &[(&Property<'_>, &Value)],
    ) -> Result<()> {
        let screen = cstr(screen)?;
        let mut ids = HashSet::new();
        if nodes
            .clone()
            .filter(|(n, _)| n.focused == Some(true))
            .count()
            > 1
            || nodes
                .clone()
                .any(|(n, _)| n.id.is_empty() || !ids.insert(n.id))
        {
            return Err(Error::invalid(
                "duplicate/empty node id or multiple focused nodes",
            ));
        }
        let previous = self.raw_status()?;
        unsafe {
            host_call!(
                self,
                gua_begin_frame,
                gua_runtime_begin_frame,
                screen.as_ptr()
            )
        }
        for (node, binding) in nodes {
            node.register(self, binding)?;
        }
        for (property, value) in observations {
            property.stage(self, value)?;
        }
        let accepted = unsafe {
            host_call!(
                self,
                gua_end_frame_checked_v1,
                gua_runtime_end_frame_checked_v1
            )
        };
        if accepted != 1 {
            return Err(Error::invalid("frame rejected"));
        }
        // A reset may have invalidated staging during frame construction.
        let current = self.raw_status()?;
        if current.session_epoch != previous.session_epoch
            || previous.frame_sequence.checked_add(1) != Some(current.frame_sequence)
        {
            return Err(Error::invalid("frame rejected"));
        }
        Ok(())
    }
    pub fn query(&self, selector: &Selector<'_>) -> Result<Json> {
        let mut s = Strings::default();
        let (id, id_match) = criterion(selector.id, &mut s)?;
        let (role, role_match) = criterion(selector.role, &mut s)?;
        let (name, name_match) = criterion(selector.name, &mut s)?;
        let (text, text_match) = criterion(selector.text, &mut s)?;
        let d = gua_selector_v1_t {
            struct_size: size_of::<gua_selector_v1_t>() as _,
            id,
            id_match,
            role,
            role_match,
            name,
            name_match,
            text,
            text_match,
            parent_id: s.optional(selector.parent)?,
            direct_child: selector.direct_child.into(),
            visible: filter(selector.visible),
            enabled: filter(selector.enabled),
        };
        query_result(read(|p, n| unsafe {
            host_call!(
                self,
                gua_query_nodes_json,
                gua_runtime_query_nodes_json,
                &d,
                p,
                n
            )
        })?)
    }
    pub fn publish_world(&self, scene: &str, objects: &[WorldObject<'_>]) -> Result<()> {
        self.publish_world_with(scene, objects, &[])
    }
    pub fn publish_world_with(
        &self,
        scene: &str,
        objects: &[WorldObject<'_>],
        observations: &[(&Property<'_>, &Value)],
    ) -> Result<()> {
        let scene = cstr(scene)?;
        ok("begin World", unsafe {
            host_call!(
                self,
                gua_begin_world_frame,
                gua_runtime_begin_world_frame,
                scene.as_ptr()
            )
        })?;
        let staged = objects
            .iter()
            .try_for_each(|o| o.register(self))
            .and_then(|_| {
                observations
                    .iter()
                    .try_for_each(|(property, value)| property.stage(self, value))
            });
        if let Err(error) = staged {
            unsafe { host_call!(self, gua_abort_world_frame, gua_runtime_abort_world_frame) };
            return Err(error);
        }
        ok("end World", unsafe {
            host_call!(self, gua_end_world_frame, gua_runtime_end_world_frame)
        })?;
        if let Some(r) = self.runtime() {
            unsafe { gua_runtime_set_world_object_tree_enabled(r, 1) }
        }
        Ok(())
    }
    pub fn world(&self) -> Result<Json> {
        self.world_for(self.profile())
    }
    pub fn world_for(&self, profile: Profile) -> Result<Json> {
        self.check_profile(profile)?;
        read(|p, n| unsafe {
            match self.runtime() {
                None => gua_copy_world_object_tree_json(self.raw(), profile as _, p, n),
                Some(r) if profile == Profile::Player => {
                    gua_runtime_copy_player_world_object_tree_json(r, p, n)
                }
                Some(r) => gua_runtime_copy_world_object_tree_json(r, p, n),
            }
        })
    }
    pub fn query_world(&self, selector: &WorldSelector<'_>, profile: Profile) -> Result<Json> {
        self.check_profile(profile)?;
        let mut s = Strings::default();
        let (id, id_match) = criterion(selector.id, &mut s)?;
        let (kind, kind_match) = criterion(selector.kind, &mut s)?;
        let (label, label_match) = criterion(selector.label, &mut s)?;
        let (tag, tag_match) = criterion(selector.tag, &mut s)?;
        let state = selector
            .state
            .map(|(k, v)| v.descriptor(k, &mut s))
            .transpose()?;
        let near = match selector.near {
            Some((id, d)) => Some(gua_world_near_v1_t {
                struct_size: size_of::<gua_world_near_v1_t>() as _,
                relative_to_object_id: s.put(id)?,
                max_distance: d,
            }),
            None => None,
        };
        let q = gua_world_selector_v2_t {
            struct_size: size_of::<gua_world_selector_v2_t>() as _,
            base: gua_world_selector_v1_t {
                struct_size: size_of::<gua_world_selector_v1_t>() as _,
                id,
                id_match,
                kind,
                kind_match,
                label,
                label_match,
                tag,
                tag_match,
                parent_id: s.optional(selector.parent)?,
                direct_child: selector.direct_child.into(),
                visible_to_player: filter(selector.visible_to_player),
                active: filter(selector.active),
                state: state.as_ref().map_or(ptr::null(), ptr::from_ref),
            },
            near: near.as_ref().map_or(ptr::null(), ptr::from_ref),
            limit: selector.limit.map_or(0, |v| v.get()),
        };
        query_result(read(|p, n| unsafe {
            match self.runtime() {
                None => gua_query_world_objects_v2_json(self.raw(), &q, profile as _, p, n),
                Some(r) if profile == Profile::Player => {
                    gua_runtime_query_player_world_objects_v2_json(r, &q, p, n)
                }
                Some(r) => gua_runtime_query_world_objects_v2_json(r, &q, p, n),
            }
        })?)
    }
}

#[cfg(test)]
mod composite_ui {
    use crate::{Action, Context, Gesture, Node, Result, Runtime, UiFeature};

    #[test]
    fn bound_rows_preserve_legacy_shape_and_invalidate_replaced_targets() -> Result<()> {
        let ctx = Context::new()?;
        let mut row = Node::new("row", "treeitem", "Saves").bind(2);
        row.node.parent = Some("tree");
        row.node.selected = Some(false);
        row.expanded = Some(false);
        let mut frame = [Node::new("tree", "tree", "Folders").bind(1), row];
        ctx.publish_bound("menu", &frame, &[])?;
        let legacy = ctx.tree()?;
        assert_eq!(legacy["schemaVersion"], 2);
        assert!(legacy["nodes"][1]["state"].get("expanded").is_none());
        assert_eq!(ctx.tree_v3()?["nodes"][1]["state"]["expanded"], false);
        let id = ctx.enqueue(Some("row"), Gesture::Expand)?;
        let request = ctx.consume_next()?.unwrap();
        assert_eq!(
            (request.id(), request.node(), request.action()),
            (id, "row", Action::Expand)
        );
        request.succeed("")?;
        let event = ctx.poll(Some(id))?.unwrap();
        assert!(event.succeeded && event.action == Action::Expand);
        let id = ctx.enqueue(Some("row"), Gesture::Collapse)?;
        frame[1].lifetime += 1;
        ctx.publish_bound("menu", &frame, &[])?;
        assert!(ctx.consume_next()?.is_none());
        let event = ctx.poll(Some(id))?.unwrap();
        assert!(!event.succeeded && event.error == crate::ffi::GUA_ACTION_ERROR_NODE_NOT_FOUND);
        assert!(ctx.poll(Some(id))?.is_none());
        frame[1].actions = Some(&[Action::Select, Action::Select]);
        assert!(ctx.publish_bound("menu", &frame, &[]).is_err());
        Ok(())
    }

    #[test]
    fn runtime_requires_explicit_opt_in_and_projects_private_children() -> Result<()> {
        let host = Runtime::new()?;
        let mut modal = Node::new("confirm", "dialog", "Confirm").bind(1);
        modal.modal = Some(true);
        let mut cancel = Node::button("cancel", "Cancel").bind(2);
        cancel.node.parent = Some("confirm");
        cancel.node.policy.private = true;
        let frame = [modal, cancel];
        assert!(host.publish_bound("save", &frame, &[]).is_err());
        assert!(host.enable_ui_features(&[]).is_err());
        host.enable_ui_features(&[UiFeature::Dialog])?;
        let version = host.version()?;
        let capabilities = version["capabilities"].as_array().unwrap();
        assert!(
            capabilities
                .iter()
                .any(|feature| feature == "semantic_ui_tree_v3")
        );
        assert!(capabilities.iter().any(|feature| feature == "ui_dialog_v1"));
        assert!(
            !capabilities
                .iter()
                .any(|feature| feature == "ui_tree_items_v1")
        );
        host.publish_bound("save", &frame, &[])?;
        assert_eq!(host.tree_v3()?["nodes"].as_array().unwrap().len(), 2);
        assert_eq!(host.player_tree_v3()?["nodes"].as_array().unwrap().len(), 1);
        Ok(())
    }

    #[cfg(feature = "testing")]
    #[test]
    fn typed_locator_resolves_branch_without_exposing_state_on_v2() -> Result<()> {
        use crate::testing::{Client, Locator, Wait};
        let ctx = Context::new()?;
        let mut row = Node::new("row", "treeitem", "Saves").bind(2);
        row.node.parent = Some("tree");
        row.node.selected = Some(false);
        row.expanded = Some(false);
        ctx.publish_bound(
            "save",
            &[Node::new("tree", "tree", "Folders").bind(1), row],
            &[],
        )?;
        let client = Client::local(&ctx)?;
        let wait = Wait::default();
        assert_eq!(client.tree_v3(&wait)?["schemaVersion"], 3);
        let folder = Locator::role("treeitem")
            .expanded(false)
            .by_action(Action::Expand);
        assert_eq!(folder.resolve(&client, &wait)?["id"], "row");
        Ok(())
    }
}
