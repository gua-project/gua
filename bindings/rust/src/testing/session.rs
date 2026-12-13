use super::*;
use crate::{Action, Node, Reset};
use std::path::PathBuf;

/// Minimal, engine-free host for local tests. Use async actions so that
/// the host thread can keep publishing and completing requests.
pub struct TestHost {
    pub context: Context,
    pub client: Client,
}
impl TestHost {
    pub fn new() -> Result<Self> {
        let context = Context::new()?;
        let client = Client::local(&context)?;
        Ok(Self { context, client })
    }
    pub fn frame(&self, screen: &str, nodes: &[Node<'_>]) -> Result<()> {
        self.context.publish(screen, nodes)
    }
    /// Apply the callback before reporting completion. A callback error or
    /// panic leaves the request guard to report a host failure.
    pub fn button(&self, id: &str, on_click: impl FnOnce() -> Result<()>) -> Result<Option<u64>> {
        if let Some(request) = self.context.consume(Action::Click, Some(id))? {
            let receipt = request.id();
            on_click()?;
            request.succeed("")?;
            Ok(Some(receipt))
        } else {
            Ok(None)
        }
    }
}

pub enum SessionTarget<'a> {
    Host(&'a Context),
    Remote(&'a Client),
}
#[derive(Default)]
pub struct SessionOptions {
    pub startup: Option<Reset>,
    pub teardown: Option<Reset>,
    pub cleanup_after_leak: bool,
    pub diagnostics: Option<(PathBuf, Json)>,
    pub wait: Wait,
}
impl SessionOptions {
    pub fn strict() -> Self {
        Self {
            startup: Some(Reset::default()),
            teardown: Some(Reset::default()),
            ..Self::default()
        }
    }
}

pub struct TestSession<'a> {
    target: SessionTarget<'a>,
    options: SessionOptions,
    finished: bool,
}
impl<'a> TestSession<'a> {
    pub fn start(target: SessionTarget<'a>, options: SessionOptions) -> Result<Self> {
        let mut session = Self {
            target,
            options,
            finished: true,
        };
        if let Some(reset) = session.options.startup {
            session.reset(reset)?;
        }
        session.finished = false;
        Ok(session)
    }
    pub fn inspect(&self) -> Result<Json> {
        match self.target {
            SessionTarget::Host(context) => context.status(),
            SessionTarget::Remote(client) => client.status(&self.options.wait),
        }
    }
    pub fn reset(&self, mut reset: Reset) -> Result<Json> {
        if reset.expected_epoch == 0 {
            reset.expected_epoch = self.inspect()?["sessionEpoch"]
                .as_u64()
                .filter(|&e| e != 0)
                .ok_or(Error::invalid("session epoch"))?;
        }
        match self.target {
            SessionTarget::Host(context) => context.reset(reset),
            SessionTarget::Remote(client) => client.reset(reset, &self.options.wait),
        }
    }
    pub fn assert_clean(&self) -> Result<()> {
        let report = self.inspect()?;
        if [
            "pendingRequestCount",
            "inFlightRequestCount",
            "unconsumedEventCount",
        ]
        .iter()
        .all(|&k| report[k] == 0)
        {
            Ok(())
        } else {
            Err(Error::new("dirty session", status::FAILED).with(report))
        }
    }
    fn teardown(&mut self, primary: Option<&Error>) -> Result<()> {
        self.finished = true;
        let leaks = self.assert_clean().err();
        let mut failures = Vec::new();
        if let (Some((root, secrets)), Some(reason)) =
            (&self.options.diagnostics, primary.or(leaks.as_ref()))
        {
            let diagnostics = match self.target {
                SessionTarget::Host(context) => context.diagnostics(),
                SessionTarget::Remote(client) => client.diagnostics(&self.options.wait),
            };
            if let Err(e) =
                diagnostics.and_then(|data| save_diagnostics(root, reason, &data, secrets))
            {
                failures.push(e);
            }
        }
        if let Some(mut reset) = self.options.teardown {
            if let Some(epoch) = leaks
                .as_ref()
                .and_then(|e| e.details["sessionEpoch"].as_u64())
                && reset.expected_epoch == 0
            {
                reset.expected_epoch = epoch;
            }
            if let Err(e) = self.reset(reset) {
                // Only discard the same inspected dirty epoch, never a new session.
                let cleanup = reset.strict
                    && self.options.cleanup_after_leak
                    && leaks.is_some()
                    && reset.expected_epoch != 0
                    && e.code == -2
                    && e.details["sessionEpoch"] == reset.expected_epoch;
                failures.push(e);
                if cleanup
                    && let Err(e) = self.reset(Reset {
                        strict: false,
                        ..reset
                    })
                {
                    failures.push(e);
                }
            }
        }
        if failures.is_empty() {
            return Ok(());
        }
        let mut error = failures.remove(0);
        if !failures.is_empty() {
            error.details = json!({"failure":error.details,"otherFailures":failures.iter().map(|e|json!({"operation":e.operation,"code":e.code,"details":e.details})).collect::<Vec<_>>()});
        }
        Err(error)
    }
    /// Explicit completion reports teardown errors. A primary error keeps its
    /// original status, request ID and details even when both operations fail.
    pub fn finish<T>(mut self, mut primary: Result<T>) -> Result<T> {
        if let Err(e) = self.teardown(primary.as_ref().err()) {
            match primary.as_mut() {
                Ok(_) => return Err(e),
                Err(err) => {
                    if !err.details.is_object() {
                        err.details = json!({"primary":err.details});
                    }
                    err.details["teardown"] =
                        json!({"operation":e.operation,"code":e.code,"details":e.details});
                }
            }
        }
        primary
    }
}
impl Drop for TestSession<'_> {
    fn drop(&mut self) {
        if !self.finished {
            let _ = self.teardown(None);
        }
    }
}
