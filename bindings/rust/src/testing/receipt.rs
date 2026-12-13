use super::*;
use crate::{Action, ActionEvent, Gesture};

struct Receipt(NonNull<gua_testing_ui_receipt_t>);
impl Drop for Receipt {
    fn drop(&mut self) {
        // The receipt only owns its local state. No network call is made.
        unsafe { gua_testing_ui_receipt_destroy(self.0.as_ptr()) }
    }
}

/// An accepted UI action. Success requires poll returning Some(report) or
/// wait returning a report. Dropping a receipt never rolls back host work.
#[must_use = "acceptance does not confirm completion"]
pub struct UiReceipt<'a> {
    raw: Receipt,
    client: &'a Client,
    id: u64,
    epoch: u64,
    finished: bool,
}

impl Locator {
    /// Resolve and enqueue once, retaining the receipt on the same connection.
    pub fn enqueue<'a>(
        &self,
        client: &'a Client,
        gesture: Gesture<'_>,
        wait: &Wait,
    ) -> Result<UiReceipt<'a>> {
        client.enqueue_ui(self.action_command(gesture), wait)
    }
}

impl Client {
    /// Consume the next queued event, including host observations (ID zero).
    /// Give a queue reader exclusive access to the host event stream. Use
    /// UiReceipt::poll instead while waiting for a dispatched operation.
    pub fn next_event(&mut self, wait: &Wait) -> Result<Option<ActionEvent>> {
        let options = cstr(&wait.options()?.to_string())?;
        let event = self
            .call("next event", |client| unsafe {
                gua_testing_next_event_v1(client, options.as_ptr(), wait.token())
            })?
            .into_json();
        if event.is_null() {
            return Ok(None);
        }
        let invalid = || Error::new("invalid action event", status::UNCONFIRMED);
        let number = |name: &str| event[name].as_u64().ok_or_else(invalid);
        let integer = |name: &str| {
            event[name]
                .as_i64()
                .and_then(|i| i32::try_from(i).ok())
                .ok_or_else(invalid)
        };
        let string = |name: &str| event[name].as_str().map(str::to_owned).ok_or_else(invalid);
        let sensitive = event["sensitive"].as_bool().ok_or_else(invalid)?;
        Ok(Some(ActionEvent {
            request_id: number("requestId")?,
            action: Action::from_code(integer("action")?)?,
            node: string("nodeId")?,
            value: if sensitive {
                String::new()
            } else {
                string("value")?
            },
            sensitive,
            succeeded: event["succeeded"].as_bool().ok_or_else(invalid)?,
            error: integer("error")?,
            session_epoch: number("sessionEpoch")?,
            frame_sequence: number("frameSequence")?,
            revision: number("revision")?,
        }))
    }

    /// Split a Testing act command at the acceptance boundary. The host is
    /// responsible for execution, including while the caller is doing other work.
    pub fn enqueue_ui(&self, command: Json, wait: &Wait) -> Result<UiReceipt<'_>> {
        let command = cstr(&wait.apply(command)?.to_string())?;
        let mut raw = ptr::null_mut();
        let result = self.call("enqueue UI", |client| unsafe {
            gua_testing_ui_begin_v1(client, command.as_ptr(), wait.token(), &mut raw)
        });
        let receipt = NonNull::new(raw).map(Receipt);
        let result = result?;
        let epoch = result.details["sessionEpoch"].as_u64().unwrap_or(0);
        if result.request_id == 0
            || epoch == 0
            || result.details["requestId"] != result.request_id
            || result.details["hostConfirmed"] != false
            || result.details["stage"] != "enqueue"
            || receipt.is_none()
        {
            return Err(Error {
                operation: "UI receipt",
                code: status::UNCONFIRMED,
                request_id: result.request_id,
                details: result.details,
            });
        }
        Ok(UiReceipt {
            raw: receipt.unwrap(),
            client: self,
            id: result.request_id,
            epoch,
            finished: false,
        })
    }
}

impl UiReceipt<'_> {
    pub fn request_id(&self) -> u64 {
        self.id
    }
    pub fn session_epoch(&self) -> u64 {
        self.epoch
    }

    /// A single request-specific poll. None means pending. A terminal result
    /// cannot be polled again or used for another connection or epoch.
    pub fn poll(&mut self, wait: &Wait) -> Result<Option<Report>> {
        self.read(wait, false)
    }
    /// Wait with a new bounded budget. Never re-enqueues the request.
    pub fn wait(mut self, wait: &Wait) -> Result<Report> {
        self.read(wait, true)?
            .ok_or(Error::new("UI completion", status::UNCONFIRMED))
    }
    fn read(&mut self, wait: &Wait, block: bool) -> Result<Option<Report>> {
        if self.finished {
            return Err(Error::invalid("finished UI receipt"));
        }
        let options = cstr(&wait.options()?.to_string())?;
        let result = self.client.call("poll UI", |_| {
            self.finished = true;
            // The native receipt borrows this client's stable handle. The
            // owner lock is held by call and &mut self excludes a second poll.
            unsafe {
                gua_testing_ui_poll_v1(
                    self.raw.0.as_ptr(),
                    i32::from(block),
                    options.as_ptr(),
                    wait.token(),
                )
            }
        })?;
        let data = &result.details;
        if result.request_id == self.id
            && data["requestId"] == self.id
            && data["sessionEpoch"] == self.epoch
            && data["stage"] == "completion"
        {
            if !block
                && data["pending"] == true
                && data["hostConfirmed"] == false
                && data.get("succeeded").is_none()
            {
                self.finished = false;
                return Ok(None);
            }
            if data["hostConfirmed"] == true
                && data["succeeded"] == true
                && data.get("pending").is_none()
            {
                return Ok(Some(result));
            }
        }
        Err(Error {
            operation: "UI completion",
            code: status::UNCONFIRMED,
            request_id: self.id,
            details: result.details,
        })
    }
}
