use super::*;
use crate::{
    Document, DocumentType, Match, Reset, Scalar, WorldSelector,
    frame::{filter, query_result},
};
use base64::{Engine, engine::general_purpose::STANDARD};
use std::time::Instant;

pub fn screenshot_png(image: &Json) -> Result<Vec<u8>> {
    let uri = image["dataUri"]
        .as_str()
        .ok_or(Error::invalid("missing screenshot"))?;
    let (prefix, data) = uri.split_once(',').ok_or(Error::invalid("image URI"))?;
    if !prefix.eq_ignore_ascii_case("data:image/png;base64") {
        return Err(Error::invalid("PNG data URI"));
    }
    let bytes = STANDARD
        .decode(data)
        .map_err(|_| Error::invalid("base64 screenshot"))?;
    let result = compare_png(None, &bytes, &json!({}))?;
    if image["width"] != result.details["width"] || image["height"] != result.details["height"] {
        return Err(Error::invalid("screenshot dimensions"));
    }
    Ok(bytes)
}

#[derive(Clone, Copy)]
pub enum ClockCommand {
    Status,
    Install {
        initial: Duration,
        step: Option<Duration>,
    },
    Pause,
    Resume,
    RunFor {
        duration: Duration,
        step: Option<Duration>,
    },
}

impl Client {
    /// Additional remote observations and controls on the same connection.
    /// Only the Testing ABI allowlist is accepted. No raw dispatch or wire ID.
    pub fn bridge(&self, command: Json, wait: &Wait) -> Result<Report> {
        let command = cstr(&command.to_string())?;
        let options = cstr(&wait.options()?.to_string())?;
        self.call("bridge", |client| unsafe {
            gua_testing_bridge_v1(client, command.as_ptr(), options.as_ptr(), wait.token())
        })
    }
    pub fn bridge_async(&self, command: Json, wait: &Wait) -> Result<Pending> {
        self.background(wait, move |client, wait| client.bridge(command, wait))
    }
    fn remote(&self, command: Json, wait: &Wait) -> Result<Json> {
        Ok(self.bridge(command, wait)?.into_json())
    }
    pub fn version(&self, required: &[&str], wait: &Wait) -> Result<Json> {
        let version = self.remote(json!({"type":"get_version"}), wait)?;
        ensure_compatible(&version, required)?;
        Ok(version)
    }
    pub fn status(&self, wait: &Wait) -> Result<Json> {
        self.remote(json!({"type":"get_context_status"}), wait)
    }
    pub fn reset(&self, options: Reset, wait: &Wait) -> Result<Json> {
        if options.expected_epoch == 0 {
            return Err(Error::invalid("expected session epoch"));
        }
        let report=self.remote(json!({"type":"reset_context","flags":options.flags,"flagsVersion":GUA_RESET_FLAGS_VERSION_CURRENT,
            "expectedSessionEpoch":options.expected_epoch,"strict":options.strict}),wait)?;
        let result = report["result"]
            .as_i64()
            .and_then(|x| i32::try_from(x).ok())
            .ok_or(Error::invalid("reset result"))?;
        if result != 1 {
            return Err(Error::new("reset", result).with(report));
        }
        if report["previousSessionEpoch"] != options.expected_epoch
            || report["sessionEpoch"]
                .as_u64()
                .is_none_or(|e| e <= options.expected_epoch)
        {
            return Err(Error::new("reset epoch", status::UNCONFIRMED).with(report));
        }
        Ok(report)
    }
    pub fn logs(&self, wait: &Wait) -> Result<Json> {
        self.remote(json!({"type":"get_logs"}), wait)
    }
    pub fn lint(&self, include_world: bool, wait: &Wait) -> Result<Json> {
        self.remote(
            json!({"type":"semantic_lint","includeWorld":include_world}),
            wait,
        )
    }
    pub fn capture(&self, after_frame: u64, wait: &Wait) -> Result<Json> {
        let data = self.remote(
            json!({"type":"capture_screenshot","afterFrameSequence":after_frame,
            "timeoutMs":wait.options()?["timeoutMs"]}),
            wait,
        )?;
        if data["requestId"].as_u64().unwrap_or(0) == 0
            || data["sessionEpoch"].as_u64().unwrap_or(0) == 0
            || data["frameSequence"].as_u64().unwrap_or(0) <= after_frame
        {
            return Err(Error::new("screenshot correlation", status::UNCONFIRMED));
        }
        Ok(data)
    }
    pub fn clock(&self, op: ClockCommand, wait: &Wait) -> Result<Json> {
        let millis = |d: Duration| d.as_secs_f64() * 1000.;
        let (mut cmd, step) = match op {
            ClockCommand::Status => (json!({"type":"get_clock"}), None),
            ClockCommand::Pause => (json!({"type":"clock_pause"}), None),
            ClockCommand::Resume => (json!({"type":"clock_resume"}), None),
            ClockCommand::Install { initial, step } => (
                json!({"type":"clock_install","initialTimeMs":millis(initial)}),
                step,
            ),
            ClockCommand::RunFor { duration, step } => (
                json!({"type":"clock_run_for","durationMs":millis(duration)}),
                step,
            ),
        };
        if let Some(s) = step {
            cmd["stepMs"] = millis(s).into();
        }
        self.remote(cmd, wait)
    }
    pub fn query_world(&self, selector: &WorldSelector<'_>, wait: &Wait) -> Result<Json> {
        let mut command = json!({"type":"query_world_objects"});
        for (name, term) in [
            ("worldId", selector.id),
            ("kind", selector.kind),
            ("tag", selector.tag),
            ("label", selector.label),
        ] {
            let (value, mode) = match term {
                Some(Match::Exact(v)) => (v, 0),
                Some(Match::Contains(v)) => (v, 1),
                Some(Match::Regex(v)) => (v, 2),
                None => continue,
            };
            command[name] = value.into();
            command[format!("{name}Match")] = mode.into();
        }
        if let Some(p) = selector.parent {
            command["parentId"] = p.into();
        }
        if selector.direct_child {
            command["directChild"] = 1.into();
        }
        if selector.visible_to_player.is_some() {
            command["visibleToPlayer"] = filter(selector.visible_to_player).into();
        }
        if selector.active.is_some() {
            command["active"] = filter(selector.active).into();
        }
        if let Some((key, value)) = selector.state {
            let raw = value.descriptor(key, &mut Strings::default())?;
            command["stateKey"] = key.into();
            command["stateType"] = raw.type_.into();
            match value {
                Scalar::Null => {}
                Scalar::String(s) => command["stateString"] = s.into(),
                Scalar::Bool(b) => command["stateBool"] = b.into(),
                _ => command["stateNumber"] = raw.number_value.into(),
            }
        }
        if let Some((id, distance)) = selector.near {
            if !distance.is_finite() || distance < 0. {
                return Err(Error::invalid("distance"));
            }
            command["relativeToObjectId"] = id.into();
            command["maxDistance"] = distance.into();
        }
        if let Some(n) = selector.limit {
            command["limit"] = n.get().into();
        }
        query_result(self.remote(command, wait)?)
    }
    pub fn observe(&self, wait: &Wait) -> Result<Json> {
        self.version(&["observe_v1"], wait)?;
        self.remote(json!({"type":"get_observe_snapshot"}), wait)
    }
    /// The subscription owns this connection. Lost cursor replies are not
    /// retried. Call close to recover the client after a confirmed unsubscribe.
    pub fn subscribe(self, wait: &Wait) -> Result<RemoteSubscription> {
        self.version(&["observe_v1"], wait)?;
        let mut reply = self.remote(json!({"type":"subscribe_observations"}), wait)?;
        let id = reply["subscriptionId"]
            .as_u64()
            .filter(|&id| id > 0)
            .ok_or(Error::invalid("subscription id"))?;
        if !reply["snapshot"].is_object() {
            return Err(Error::invalid("subscription snapshot"));
        }
        Ok(RemoteSubscription {
            client: Some(self),
            id,
            source: reply["snapshot"]["document"]["sourceId"].clone(),
            profile: reply["snapshot"]["document"]["profile"].clone(),
            epoch: reply["snapshot"]["document"]["sessionEpoch"].clone(),
            initial: reply["snapshot"].take(),
        })
    }
    pub fn spatial_info(&self, wait: &Wait) -> Result<Document> {
        let data = self.remote(json!({"type":"get_spatial_info"}), wait)?;
        Document::parse(DocumentType::Advertisement, &data.to_string())
    }
    pub fn spatial_batch(&self, batch: &Document, wait: &Wait) -> Result<Document> {
        let start = Instant::now();
        let remaining = || Wait {
            timeout: wait.timeout.saturating_sub(start.elapsed()),
            ..wait.clone()
        };
        let data = Document::parse(DocumentType::Batch, &batch.json()?.to_string())?.json()?;
        let queries = data["queries"]
            .as_array()
            .filter(|q| !q.is_empty())
            .ok_or(Error::invalid("empty batch"))?;
        let id = &data["batchId"];
        self.spatial_info(&remaining())?;
        self.remote(
            json!({"type":"query_spatial_batch","batch":data}),
            &remaining(),
        )?;
        let result = remaining().until(
            "spatial batch",
            |w| self.remote(json!({"type":"poll_spatial_batch","batchId":id}), w),
            |v| !v.is_null(),
        );
        let wire = match result {
            Ok(value) => value,
            Err(mut e) => {
                let cleanup = self.remote(
                    json!({"type":"cancel_spatial_batch","batchId":id}),
                    &Wait::new(Duration::from_millis(250)),
                );
                e.details = json!({"batchId":id,"stage":"completion","hostConfirmed":false,"primary":e.details,"cleanupStatus":cleanup.err().map_or(0,|x|x.code)});
                return Err(e);
            }
        };
        let result = Document::parse(DocumentType::BatchResult, &wire.to_string())?;
        let items = wire["items"]
            .as_array()
            .ok_or(Error::invalid("spatial items"))?;
        if &wire["batchId"] != id
            || items.len() != queries.len()
            || items
                .iter()
                .zip(queries)
                .any(|(r, q)| r["queryId"] != q["queryId"] || r["requestId"] != q["requestId"])
        {
            return Err(Error::new("spatial correlation", status::UNCONFIRMED));
        }
        Ok(result)
    }
    pub fn input_actions(&self, metadata: bool, wait: &Wait) -> Result<Json> {
        self.remote(
            json!({"type":if metadata {"get_game_input_actions_v2"}else{"get_game_input_actions"}}),
            wait,
        )
    }
    pub fn input_state(&self, wait: &Wait) -> Result<Json> {
        self.remote(json!({"type":"get_game_input_state"}), wait)
    }
}

pub struct RemoteSubscription {
    client: Option<Client>,
    id: u64,
    source: Json,
    profile: Json,
    epoch: Json,
    pub initial: Json,
}
impl RemoteSubscription {
    pub fn client(&self) -> Result<&Client> {
        self.client
            .as_ref()
            .ok_or(Error::new("lost cursor", status::DISCONNECTED))
    }
    pub fn poll(&mut self, wait: &Wait) -> Result<Json> {
        let result = self
            .client()?
            .remote(
                json!({"type":"poll_observations","subscriptionId":self.id}),
                wait,
            )
            .and_then(|data| {
                let doc = &data["document"];
                if doc["sourceId"] != self.source
                    || doc["profile"] != self.profile
                    || (doc["sessionEpoch"] != self.epoch && doc["status"] != "stale_session")
                {
                    return Err(Error::new("Observe cursor identity", status::UNCONFIRMED));
                }
                Ok(data)
            });
        // An explicit rejection has a known outcome and does not move
        // the cursor. A lost or malformed success may have advanced it.
        if matches!(&result,Err(e) if !matches!(e.code,status::REJECTED|status::UNSUPPORTED)) {
            self.client = None;
        }
        result
    }
    pub fn close(mut self, wait: &Wait) -> Result<Client> {
        let client = self
            .client
            .take()
            .ok_or(Error::new("lost cursor", status::DISCONNECTED))?;
        let result = client.remote(
            json!({"type":"unsubscribe_observations","subscriptionId":self.id}),
            wait,
        )?;
        if !result.is_null() {
            return Err(Error::invalid("unsubscribe"));
        }
        Ok(client)
    }
}
