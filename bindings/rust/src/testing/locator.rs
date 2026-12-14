use super::*;
use crate::{Action, Gesture};
use std::{thread, time::Instant};

/// A query, not a cached node. The host resolves it again before dispatch.
#[derive(Clone)]
pub struct Locator {
    selector: Json,
    filter: Json,
}
impl Locator {
    pub fn from_selector(selector: Json) -> Result<Self> {
        if !selector.is_object() {
            return Err(Error::invalid("selector"));
        }
        Ok(Self {
            selector,
            filter: json!({}),
        })
    }
    fn simple(selector: Json) -> Self {
        Self {
            selector,
            filter: json!({}),
        }
    }
    pub fn any() -> Self {
        Self::simple(json!({}))
    }
    pub fn id(id: &str) -> Self {
        Self::simple(json!({"id":{"value":id}}))
    }
    pub fn role(role: &str) -> Self {
        Self::simple(json!({"role":{"value":role}}))
    }
    pub fn text(text: &str) -> Self {
        Self::simple(json!({"text":{"value":text}}))
    }
    pub fn named(mut self, name: &str) -> Self {
        self.selector["name"] = json!({"value":name});
        self
    }
    pub fn within(mut self, parent: &str, direct: bool) -> Self {
        self.selector["scope"] = json!({"parentId":parent,"directChild":direct});
        self
    }
    pub fn visible(mut self, value: bool) -> Self {
        self.selector["visible"] = value.into();
        self
    }
    pub fn enabled(mut self, value: bool) -> Self {
        self.selector["enabled"] = value.into();
        self
    }
    pub fn focused(mut self, value: bool) -> Self {
        self.filter["focused"] = value.into();
        self
    }
    pub fn checked(mut self, value: bool) -> Self {
        self.filter["checked"] = value.into();
        self
    }
    pub fn expanded(mut self, value: bool) -> Self {
        self.filter["expanded"] = value.into();
        self
    }
    pub fn modal(mut self, value: bool) -> Self {
        self.filter["modal"] = value.into();
        self
    }
    pub fn selected(mut self, value: bool) -> Self {
        self.filter["selected"] = value.into();
        self
    }
    pub fn by_action(mut self, action: Action) -> Self {
        self.filter["byAction"] = action.name().into();
        self
    }
    pub fn value(mut self, value: &str, contains: bool) -> Self {
        self.filter["value"] = value.into();
        self.filter["contains"] = contains.into();
        self
    }
    pub fn command(&self, op: &str) -> Json {
        json!({"op":op,"selector":self.selector,"filter":self.filter})
    }
    pub fn query(&self, client: &Client, wait: &Wait) -> Result<Json> {
        let data = client.execute(self.command("query"), wait)?.into_json();
        if !data["nodes"].is_array() {
            return Err(Error::new("query", status::UNSUPPORTED));
        }
        Ok(data)
    }
    pub fn resolve(&self, client: &Client, wait: &Wait) -> Result<Json> {
        let mut data = client.execute(self.command("resolve"), wait)?.into_json();
        if data["nodes"].as_array().map(Vec::len) != Some(1)
            || data["nodeId"] != data["nodes"][0]["id"]
        {
            return Err(Error::new("resolve", status::UNCONFIRMED).with(data));
        }
        Ok(data["nodes"][0].take())
    }
    pub fn wait_for_count(&self, client: &Client, count: usize, wait: &Wait) -> Result<Json> {
        self.expect_count(client, wait, |n| n == count)
    }
    pub fn wait_for_minimum_count(
        &self,
        client: &Client,
        minimum: usize,
        wait: &Wait,
    ) -> Result<Json> {
        self.expect_count(client, wait, |n| n >= minimum)
    }
    pub fn expect_count(
        &self,
        client: &Client,
        wait: &Wait,
        mut condition: impl FnMut(usize) -> bool,
    ) -> Result<Json> {
        wait.until(
            "node count",
            |w| self.query(client, w),
            |data| data["nodes"].as_array().is_some_and(|a| condition(a.len())),
        )
    }
    pub fn expect(
        &self,
        client: &Client,
        wait: &Wait,
        mut assertion: impl FnMut(&Json) -> bool,
    ) -> Result<Json> {
        let mut result = wait.until(
            "node assertion",
            |w| Ok(client.execute(self.command("resolve"), w)?.into_json()),
            |data| {
                data["nodes"]
                    .as_array()
                    .is_some_and(|a| a.len() == 1 && assertion(&a[0]))
            },
        )?;
        Ok(result["nodes"][0].take())
    }
    pub fn wait_for_hidden(&self, client: &Client, wait: &Wait) -> Result<()> {
        client.execute(self.command("hidden"), wait).map(drop)
    }
    pub fn wait_for_actionable(&self, client: &Client, action: Action, wait: &Wait) -> Result<()> {
        let mut command = self.command("actionable");
        command["action"] = action.name().into();
        client.execute(command, wait).map(drop)
    }
    pub fn action_command(&self, gesture: Gesture<'_>) -> Json {
        let mut command = self.command("act");
        command["action"] = gesture.action().name().into();
        command["arguments"] = match gesture {
            Gesture::Click | Gesture::Focus | Gesture::Expand | Gesture::Collapse => json!({}),
            Gesture::SetValue { value, sensitive } => json!({"value":value,"sensitive":sensitive}),
            Gesture::SetChecked(checked) => json!({"checked":checked}),
            Gesture::Select(value) => json!({"value":value}),
            Gesture::Scroll { x, y, lines } => {
                json!({"deltaX":x,"deltaY":y,"scrollUnit":i32::from(lines)})
            }
            Gesture::PressKey { key, modifiers } => json!({"key":key,"modifiers":modifiers}),
        };
        command
    }
    pub fn act(&self, client: &Client, gesture: Gesture<'_>, wait: &Wait) -> Result<Report> {
        client.execute(self.action_command(gesture), wait)
    }
    pub fn act_async(&self, client: &Client, gesture: Gesture<'_>, wait: &Wait) -> Result<Pending> {
        client.execute_async(self.action_command(gesture), wait)
    }
    pub fn expand(&self, client: &Client, wait: &Wait) -> Result<Report> {
        self.act(client, Gesture::Expand, wait)
    }
    pub fn collapse(&self, client: &Client, wait: &Wait) -> Result<Report> {
        self.act(client, Gesture::Collapse, wait)
    }
    /// Resolve a treeitem and select that same ID. Other roles require a value.
    pub fn select_item(&self, client: &Client, wait: &Wait) -> Result<Report> {
        let mut command = self.command("act");
        command["action"] = Action::Select.name().into();
        client.execute(command, wait)
    }
    pub fn click(&self, client: &Client, wait: &Wait) -> Result<Report> {
        self.act(client, Gesture::Click, wait)
    }
}

impl Client {
    /// Polling the same frame twice cannot establish stability. A new
    /// session or revision starts its own run of distinct published frames.
    pub fn wait_for_stable_snapshot(&self, frames: usize, wait: &Wait) -> Result<Json> {
        if frames == 0 {
            return Err(Error::invalid("stable frame count"));
        }
        let (mut last, mut seen) = (None, 0);
        wait.poll_until(
            "stable snapshot",
            true,
            |w| self.tree(w),
            |tree| {
                let (Some(epoch), Some(frame), Some(revision)) = (
                    tree["sessionEpoch"].as_u64(),
                    tree["frameSequence"].as_u64(),
                    tree["revision"].as_u64(),
                ) else {
                    return false;
                };
                let current = (epoch, frame, revision);
                if last != Some(current) {
                    if last.is_some_and(|(e, f, r)| e == epoch && f < frame && r == revision) {
                        seen += 1;
                    } else {
                        seen = 1;
                    }
                    last = Some(current);
                }
                seen >= frames
            },
        )
    }
    pub fn press_key(&self, key: &str, modifiers: u32, wait: &Wait) -> Result<Report> {
        self.execute(json!({"op":"act","currentFocus":true,"action":"press_key","arguments":{"key":key,"modifiers":modifiers}}),wait)
    }
    pub fn wait_for_ui(&self, wait: &Wait, predicate: impl FnMut(&Json) -> bool) -> Result<Json> {
        wait.until("UI assertion", |w| self.tree(w), predicate)
    }
    pub fn wait_for_world(
        &self,
        wait: &Wait,
        predicate: impl FnMut(&Json) -> bool,
    ) -> Result<Json> {
        wait.until("world assertion", |w| self.world(w), predicate)
    }
}

impl Wait {
    // Every read uses the remainder of a single monotonic budget. Never
    // retry a side effect. Predicates run in Rust after the native call.
    pub(super) fn until(
        &self,
        operation: &'static str,
        read: impl FnMut(&Self) -> Result<Json>,
        predicate: impl FnMut(&Json) -> bool,
    ) -> Result<Json> {
        self.poll_until(operation, false, read, predicate)
    }
    fn poll_until(
        &self,
        operation: &'static str,
        allow_reset: bool,
        mut read: impl FnMut(&Self) -> Result<Json>,
        mut predicate: impl FnMut(&Json) -> bool,
    ) -> Result<Json> {
        self.options()?;
        let start = Instant::now();
        let mut last = Json::Null;
        let mut epoch = None;
        loop {
            let remaining = self.timeout.saturating_sub(start.elapsed());
            if self.cancel.as_ref().is_some_and(CancelToken::is_cancelled) {
                return Err(Error::new(operation, status::CANCELLED).with(last));
            }
            if remaining.is_zero() {
                return Err(Error::new(operation, status::TIMEOUT).with(last));
            }
            last = read(&Self {
                timeout: remaining,
                ..self.clone()
            })?;
            if !allow_reset
                && let Some(current) = last["sessionEpoch"].as_u64()
                && epoch.replace(current).is_some_and(|e| e != current)
            {
                return Err(Error::new(operation, status::UNCONFIRMED).with(last));
            }
            if predicate(&last)
                && start.elapsed() <= self.timeout
                && !self.cancel.as_ref().is_some_and(CancelToken::is_cancelled)
            {
                return Ok(last);
            }
            let until = start
                .elapsed()
                .saturating_add(self.interval)
                .min(self.timeout);
            loop {
                let delay = until.saturating_sub(start.elapsed());
                if delay.is_zero() || self.cancel.as_ref().is_some_and(CancelToken::is_cancelled) {
                    break;
                }
                thread::sleep(delay.min(Duration::from_millis(10)));
            }
        }
    }
}
