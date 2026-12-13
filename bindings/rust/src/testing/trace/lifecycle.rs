use super::*;
use crate::Gesture;

enum Reader<'a> {
    Context(&'a Context),
    Client(&'a Client, Wait),
}

impl Reader<'_> {
    fn collect(&self, trace: &mut Trace, cursor: Option<&Json>) -> Result<Json> {
        trace.writer.check_open()?;
        // Never access Debug diagnostics on behalf of a Player trace.
        let diagnostics = match (trace.profile, self) {
            (Profile::Player, _) => Err(Error::new("Debug lifecycle required", status::REJECTED)),
            (_, Self::Context(ctx)) => ctx
                .check_profile(Profile::Debug)
                .and_then(|_| ctx.diagnostics()),
            (_, Self::Client(client, wait)) => client.diagnostics(wait),
        };
        let mut command = json!({"op":"lifecycle","failed":diagnostics.is_err(),
            "journal":diagnostics.as_ref().ok().and_then(|d|d.get("traceLifecycle"))});
        if let Some(c) = cursor {
            command["sourceId"] = c["sourceId"].clone();
            command["after"] = c["lastSequence"].clone();
        }
        let result = trace.write(command);
        diagnostics?;
        Ok(result?.into_json())
    }
}

/// Scope for the Debug diagnostics journal. Capture explicitly at operation
/// boundaries; finish (also attempted on drop) reads the final batch. Host
/// operations remain on their owning thread. No completion queue is polled.
pub struct TraceLifecycle<'a> {
    trace: &'a mut Trace,
    sources: Vec<(Reader<'a>, Json)>,
    finished: bool,
}

impl Trace {
    pub fn watch<'a>(&'a mut self, host: &'a Context) -> Result<TraceLifecycle<'a>> {
        TraceLifecycle::new(self, Reader::Context(host))
    }
    pub fn watch_client<'a>(
        &'a mut self,
        client: &'a Client,
        wait: &Wait,
    ) -> Result<TraceLifecycle<'a>> {
        TraceLifecycle::new(self, Reader::Client(client, wait.clone()))
    }
    /// Capture a check while preserving its return value, original error or
    /// panic. Capture errors are reported separately by the trace writer.
    pub fn assertion<T>(&mut self, label: &str, check: impl FnOnce() -> Result<T>) -> Result<T> {
        let step = self.begin("assertion", label);
        let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(check));
        if let Ok(step) = step {
            let (result, data) = match &outcome {
                Ok(Ok(_)) => ("passed", json!({"truth":"true","expectedState":"observed"})),
                Ok(Err(e)) => (
                    caller_outcome(e),
                    json!({"truth":"unknown","status":e.code}),
                ),
                Err(_) => ("failed", json!({"truth":"unknown","failureType":"panic"})),
            };
            let _ = self.record(&step, "assertion.result", &data, false);
            let _ = self.end(&step, result);
        }
        outcome.unwrap_or_else(|panic| std::panic::resume_unwind(panic))
    }
}

fn caller_outcome(error: &Error) -> &'static str {
    match error.code {
        status::CANCELLED => "interrupted",
        status::TIMEOUT | status::DISCONNECTED | status::UNCONFIRMED => "unknown",
        _ => "failed",
    }
}

impl<'a> TraceLifecycle<'a> {
    fn new(trace: &'a mut Trace, source: Reader<'a>) -> Result<Self> {
        let baseline = source.collect(trace, None)?;
        Ok(Self {
            trace,
            sources: vec![(source, baseline)],
            finished: false,
        })
    }
    /// Additional connections share the writer's per-source deduplication.
    pub fn add_client(&mut self, client: &'a Client, wait: &Wait) -> Result<()> {
        self.add(Reader::Client(client, wait.clone()))
    }
    pub fn add_context(&mut self, host: &'a Context) -> Result<()> {
        self.add(Reader::Context(host))
    }
    fn add(&mut self, source: Reader<'a>) -> Result<()> {
        if self.sources.len() >= 64 {
            return Err(Error::invalid("trace source limit"));
        }
        let cursor = source.collect(self.trace, None)?;
        self.sources.push((source, cursor));
        Ok(())
    }
    pub fn trace(&mut self) -> &mut Trace {
        self.trace
    }

    /// Bind a step to an observed receipt from the primary host. UI has no
    /// input owner. For game input supply the actual connection's owner ID.
    pub fn correlate(
        &mut self,
        step: &str,
        epoch: u64,
        request: u64,
        input_owner: Option<u64>,
    ) -> Result<()> {
        if epoch == 0 || request == 0 {
            return Err(Error::invalid("trace request identity"));
        }
        let source = self.source_id(input_owner)?;
        self.trace
            .write(json!({"op":"correlate","stepId":step,"request":{
                "sourceId":source,"sessionEpoch":epoch.to_string(),"requestId":request.to_string()
            }}))
            .map(drop)
    }

    fn source_id(&self, owner: Option<u64>) -> Result<String> {
        let source = self.sources[0].1["sourceId"]
            .as_str()
            .ok_or(Error::invalid("trace source"))?;
        let domain = owner
            .map(|id| format!("input:{id}"))
            .unwrap_or_else(|| "ui:0".into());
        Ok(format!("native:{source}:{domain}"))
    }

    /// Automatically associate a Locator operation on the watched client
    /// with the host journal. Trace failures never replace the action result.
    pub fn act(
        &mut self,
        label: &str,
        locator: &Locator,
        gesture: Gesture<'_>,
        wait: &Wait,
    ) -> Result<Report> {
        let Reader::Client(client, _) = self.sources[0].0 else {
            return Err(Error::invalid("watch a client for traced actions"));
        };
        let step = self.trace.begin("action", label);
        if let Ok(step) = &step {
            let selector = locator.command("query");
            let sensitive = matches!(
                gesture,
                Gesture::SetValue {
                    sensitive: true,
                    ..
                }
            );
            let _ = self
                .trace
                .record(step, "selector", &selector["selector"], sensitive);
        }
        let result = locator.act(client, gesture, wait);
        if let Ok(step) = step {
            if let Ok(source) = self.source_id(None) {
                let _ = self.trace.action(&step, &source, &result);
            }
            let _ = self.trace.end(
                &step,
                result
                    .as_ref()
                    .err()
                    .map(caller_outcome)
                    .unwrap_or("passed"),
            );
        }
        let _ = self.capture();
        result
    }

    /// Number of new phases recorded. A second read of the same host data
    /// yields zero, including when read through a different connection.
    pub fn capture(&mut self) -> Result<u64> {
        let mut count = 0;
        let mut first_error = None;
        for (reader, cursor) in &mut self.sources {
            match reader.collect(self.trace, Some(cursor)) {
                Ok(next) => {
                    count += next["accepted"]
                        .as_u64()
                        .ok_or(Error::invalid("trace lifecycle count"))?;
                    *cursor = next;
                }
                Err(e) => {
                    first_error.get_or_insert(e);
                }
            }
        }
        match first_error {
            Some(e) => Err(e),
            None => Ok(count),
        }
    }
    pub fn finish(mut self) -> Result<u64> {
        self.finished = true;
        self.capture()
    }
}

impl Drop for TraceLifecycle<'_> {
    fn drop(&mut self) {
        if !self.finished {
            let _ = self.capture();
        }
    }
}
