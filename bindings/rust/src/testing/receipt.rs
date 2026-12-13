use super::*;
use crate::{Action, ActionEvent, Gesture, Input, Inputs};
use std::sync::MutexGuard;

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
        let outcome = completion(result, self.id, self.epoch, "completion", block)?;
        self.finished = outcome.is_some();
        Ok(outcome)
    }
}

fn completion(
    result: Report,
    id: u64,
    epoch: u64,
    stage: &'static str,
    block: bool,
) -> Result<Option<Report>> {
    let data = &result.details;
    if result.request_id == id
        && data["requestId"] == id
        && data["sessionEpoch"] == epoch
        && data["stage"] == stage
    {
        if !block
            && data["pending"] == true
            && data["hostConfirmed"] == false
            && data.get("succeeded").is_none()
        {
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
        operation: stage,
        code: status::UNCONFIRMED,
        request_id: id,
        details: result.details,
    })
}

struct InputSlot<'a> {
    raw: NonNull<gua_testing_input_receipt_t>,
    owner: MutexGuard<'a, Handle>,
}
impl Drop for InputSlot<'_> {
    fn drop(&mut self) {
        // Keep the connection exclusive until any pending input has been
        // invalidated and the native receipt has stopped borrowing the client.
        unsafe { gua_testing_input_receipt_destroy(self.raw.as_ptr()) };
        self.owner.interrupt_if_closed();
    }
}

/// A single live input on its owning connection. Dropping it while pending
/// disconnects the session. A confirmed hold still needs explicit release.
#[must_use = "an input receipt is not confirmation of execution"]
pub struct InputReceipt<'a> {
    slot: Option<InputSlot<'a>>,
    id: u64,
    epoch: u64,
}
impl Client {
    /// Accept a live game input and reserve the client until the result is
    /// known. For an unrelated worker use a separate connection.
    pub fn enqueue_input(
        &self,
        input: &Input<'_>,
        allowed: Inputs,
        guard: Option<&DispatchGuard>,
        wait: &Wait,
    ) -> Result<InputReceipt<'_>> {
        let command = cstr(
            &wait
                .apply(input_command(input, allowed, guard)?)?
                .to_string(),
        )?;
        let owner = self
            .0
            .try_lock()
            .map_err(|_| Error::new("busy client", status::REJECTED))?;
        let mut raw = ptr::null_mut();
        let result = Report::take("enqueue input", unsafe {
            gua_testing_input_begin_v1(owner.raw.as_ptr(), command.as_ptr(), wait.token(), &mut raw)
        });
        owner.interrupt_if_closed();
        let slot = NonNull::new(raw).map(|raw| InputSlot { raw, owner });
        let report = result?;
        let epoch = report.details["sessionEpoch"].as_u64().unwrap_or(0);
        if slot.is_none()
            || epoch == 0
            || report.request_id == 0
            || report.details["requestId"] != report.request_id
            || report.details["stage"] != "input-enqueue"
            || report.details["pending"] != true
            || report.details["hostConfirmed"] != false
        {
            return Err(Error {
                operation: "input receipt",
                code: status::UNCONFIRMED,
                request_id: report.request_id,
                details: report.details,
            });
        }
        Ok(InputReceipt {
            slot,
            id: report.request_id,
            epoch,
        })
    }
}
impl InputReceipt<'_> {
    pub fn request_id(&self) -> u64 {
        self.id
    }
    pub fn session_epoch(&self) -> u64 {
        self.epoch
    }
    pub fn poll(&mut self, wait: &Wait) -> Result<Option<Report>> {
        self.read(wait, false)
    }
    pub fn wait(mut self, wait: &Wait) -> Result<Report> {
        self.read(wait, true)?
            .ok_or(Error::new("input completion", status::UNCONFIRMED))
    }
    fn read(&mut self, wait: &Wait, block: bool) -> Result<Option<Report>> {
        let options = cstr(&wait.options()?.to_string())?;
        let slot = self
            .slot
            .take()
            .ok_or(Error::invalid("finished input receipt"))?;
        let result = Report::take("poll input", unsafe {
            gua_testing_input_poll_v1(
                slot.raw.as_ptr(),
                i32::from(block),
                options.as_ptr(),
                wait.token(),
            )
        })?;
        let outcome = completion(result, self.id, self.epoch, "input-completion", block)?;
        if outcome.is_none() {
            self.slot = Some(slot);
        }
        Ok(outcome)
    }
}
