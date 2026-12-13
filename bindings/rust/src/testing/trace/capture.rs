use super::*;

#[derive(Clone, Copy)]
pub struct TreeCapture<'a> {
    pub profile: Profile,
    pub channel: &'a str,
    pub reason: &'a str,
    pub source: &'a str,
    pub expected_epoch: Option<u64>,
}

impl Trace {
    fn require_profile(&mut self, step: &str, profile: Profile) -> Result<()> {
        if self.profile != profile {
            self.capture_failure(step, "attachment", "profile-mismatch");
            return Err(Error::new("trace profile mismatch", status::REJECTED));
        }
        Ok(())
    }
    /// Capture already authorized JSON. Never call a getter from a
    /// different profile. Use the same redaction as the native writer
    /// before validating the projection that readers will see.
    pub fn capture(
        &mut self,
        step: &str,
        profile: Profile,
        schema: &str,
        get: impl FnOnce() -> Result<Json>,
    ) -> Result<()> {
        self.require_profile(step, profile)?;
        let mut content =
            get().inspect_err(|_| self.capture_failure(step, "attachment", "attachment-failed"))?;
        self.validate_attachment(schema, &mut content)
            .inspect_err(|_| self.capture_failure(step, "attachment", "attachment-invalid"))?;
        self.attach(step, schema, &content, false)
    }

    fn validate_attachment(&self, schema: &str, content: &mut Json) -> Result<()> {
        if schema == "gua.diagnostics.v1" {
            if !crate::distribution::validate_json("diagnostics.schema.json", &content.to_string())?
            {
                return Err(Error::invalid("trace diagnostics"));
            }
            content.as_object_mut().unwrap().remove("screenshot");
        }
        let contract = match schema {
            "gua.diagnostics.v1" => Some("trace-diagnostics.schema.json"),
            "gua.trace.recording.v1" => Some("trace-recording.schema.json"),
            _ => None,
        };
        if let Some(name) = contract
            && !crate::distribution::validate_json(
                name,
                &redact(content, &self.secrets, false)?.to_string(),
            )?
        {
            return Err(Error::invalid("trace attachment projection"));
        }
        Ok(())
    }
    /// The tree getter must read the indicated profile. On a stale or
    /// failed read, record a gap without snapshot data, never an empty tree.
    pub fn tree(
        &mut self,
        step: &str,
        scope: TreeCapture<'_>,
        get: impl FnOnce() -> Result<Json>,
    ) -> Result<String> {
        self.require_profile(step, scope.profile)?;
        let contract = match scope.channel {
            "ui" => "ui-tree.schema.json",
            "world" => "world-object-tree.schema.json",
            _ => return Err(Error::invalid("trace tree channel")),
        };
        let mut command = json!({"op":"observe","stepId":step,"channel":scope.channel,"reason":scope.reason,
            "availability":"failed","host":{"sourceId":scope.source,"sessionEpoch":scope.expected_epoch.unwrap_or(0).to_string()}});
        let read = get().and_then(|mut data|{
            if !crate::distribution::validate_json(contract,&data.to_string())?
                || !crate::distribution::validate_json(contract,&redact(&data,&self.secrets,false)?.to_string())? {
                return Err(Error::invalid("trace tree projection"));
            }
            let metadata=|field:&str|data[field].as_u64().ok_or(Error::invalid("trace host reference"));
            let epoch=metadata("sessionEpoch")?;
            if epoch==0 {return Err(Error::invalid("trace epoch"))}
            command["host"]=json!({"sourceId":scope.source,"sessionEpoch":epoch.to_string(),
                "frame":metadata("frameSequence")?.to_string(),"revision":metadata("revision")?.to_string()});
            if scope.expected_epoch.is_some_and(|n|n!=epoch) {
                command["availability"]="stale".into();
                return Err(Error::new("trace epoch mismatch",status::UNCONFIRMED));
            }
            for name in ["sessionEpoch","revision","frameSequence"] {
                data.as_object_mut().unwrap().remove(name);
            }
            command["availability"]="available".into();
            command["content"]=data;
            Ok(())
        });
        let observation = self.write(command)?;
        read?;
        Ok(observation.text()?.to_owned())
    }
    /// A trace projection is opaque. Persist a separate Recording file
    /// when replay is needed. The reference IDs stay decimal strings.
    pub fn recording(&mut self, step: &str, profile: Profile, recording: &Recording) -> Result<()> {
        self.require_profile(step, profile)?;
        let document = recording.document();
        validate_recording(&document.to_string())
            .map(drop)
            .inspect_err(|_| self.capture_failure(step, "attachment", "attachment-invalid"))?;
        self.capture(step, profile, "gua.trace.recording.v1", || {
            Ok(json!({"schemaVersion":1,"recording":document}))
        })?;
        let steps:Vec<_>=document["steps"].as_array().unwrap().iter().enumerate().map(|(i,s)|{
            json!({"index":i,"requestId":s["requestId"].as_u64().unwrap_or(0).to_string(),
                "eventId":s["eventId"].as_u64().unwrap_or(0).to_string(),"secretKey":s["secretKey"]})
        }).collect();
        self.attach(
            step,
            "gua.recording.references.v1",
            &json!({"schemaVersion":1,"steps":steps}),
            false,
        )
    }
    /// Attach only pixels explicitly authorized for this trace. No
    /// screenshot is requested. Mask pixel secrets before calling this.
    pub fn screenshot(
        &mut self,
        step: &str,
        observation: &str,
        image: &Json,
        pixels_authorized: bool,
    ) -> Result<()> {
        let checked = || {
            if !pixels_authorized || observation.is_empty() {
                return Err(Error::new("screenshot authorization", status::REJECTED));
            }
            let uri = image["dataUri"]
                .as_str()
                .ok_or(Error::invalid("screenshot URI"))?;
            let width = image["width"].as_u64().unwrap_or(0);
            let height = image["height"].as_u64().unwrap_or(0);
            if !uri.starts_with("data:image/png;base64,")
                || uri.len() > 4 * 1024 * 1024
                || !(1..=8192).contains(&width)
                || !(1..=8192).contains(&height)
                || width * height > 16_777_216
            {
                return Err(Error::invalid("trace screenshot limits"));
            }
            screenshot_png(image)?;
            let profile = if self.profile == Profile::Debug {
                "debug"
            } else {
                "player"
            };
            let content = json!({"schemaVersion":1,"profile":profile,"pixelPolicy":"caller-authorized","observationId":observation,
                "screenshot":{"dataUri":uri,"width":width,"height":height}});
            if redact(&content, &self.secrets, false)? != content {
                return Err(Error::invalid("trace screenshot redaction"));
            }
            Ok(content)
        };
        match checked() {
            Ok(content) => self.attach(step, "gua.trace.screenshot.v1", &content, false),
            Err(e) => {
                self.capture_failure(step, "screenshot", "screenshot-unavailable");
                Err(e)
            }
        }
    }
}
