//! Timed Segment v1. The shared ABI owns file validation and conversion.
//! The local driver schedules against a monotonic clock on the game thread.
use super::*;
use crate::{Guard, Input, InputKind, InputSession, Operation, Profile, Runtime};
use std::{
    collections::{HashSet, VecDeque},
    fs,
    path::Path,
    thread,
    time::Instant,
};

#[derive(Clone)]
pub struct TimedSegment(Json);

/// A failed or cancelled run still owns its values-free partial evidence.
#[must_use = "inspect the outcome or call require_success"]
pub struct TimedResult(Json);

impl TimedResult {
    pub fn parse(raw: &str) -> Result<Self> {
        check_build()?;
        let input = cstr(raw)?;
        Ok(Self(
            Report::take("timed result", unsafe {
                gua_testing_timed_result_v1(input.as_ptr())
            })?
            .into_json(),
        ))
    }
    pub fn envelope(&self) -> &Json {
        &self.0
    }
    pub fn require_success(&self) -> Result<()> {
        let code = match self.0["result"]["outcome"].as_u64() {
            Some(0) => return Ok(()),
            Some(2) => status::CANCELLED,
            Some(3 | 4) => status::TIMEOUT,
            _ => status::FAILED,
        };
        Err(Error::new("timed segment", code).with(self.0.clone()))
    }
    pub fn attach(&self, trace: &mut Trace, step: &str) -> Result<()> {
        trace.attach(step, "gua.timed-segment-result.v1", &self.0, false)
    }
}

impl TimedSegment {
    fn read(raw: &str, options: Option<&Json>) -> Result<Self> {
        check_build()?;
        let mut s = Strings::default();
        Ok(Self(
            Report::take("timed segment", unsafe {
                gua_testing_timed_segment_v1(
                    s.put(raw)?,
                    s.optional(options.map(Json::to_string).as_deref())?,
                )
            })?
            .into_json(),
        ))
    }
    pub fn parse(raw: &str) -> Result<Self> {
        Self::read(raw, None)
    }
    pub fn from_recording(raw: &str, options: &Json) -> Result<Self> {
        Self::read(raw, Some(options))
    }
    pub fn load(path: &Path) -> Result<Self> {
        Self::parse(&fs::read_to_string(path)?)
    }
    pub fn save(&self, path: &Path) -> Result<()> {
        artifacts::save(path, self.0.to_string().as_bytes())
    }
    pub fn document(&self) -> &Json {
        &self.0
    }

    /// Resolve all secrets and confirmations *before* creating an owner. The
    /// host must consume and apply in FIFO order. Pump must return promptly,
    /// including during cleanup. The mutable borrow excludes concurrent runs.
    pub fn run<'r>(
        &self,
        runtime: &'r mut Runtime,
        profile: Profile,
        cancel: Option<&CancelToken>,
        mut secret: impl FnMut(&str) -> Option<Json>,
        mut confirm: impl FnMut(&Json) -> bool,
        mut pump: impl FnMut(&'r Runtime) -> Result<()>,
    ) -> Result<TimedResult> {
        let plan = &self.0;
        let cancelled = || cancel.is_some_and(CancelToken::is_cancelled);
        let check = || {
            if cancelled() {
                Err(Error::new("timed preflight", status::CANCELLED))
            } else {
                Ok(())
            }
        };
        check()?;
        if plan["clock"] == 1
            || plan["requireApplicationTimes"] == true
            || plan["requireSameTickApplication"] == true
        {
            return Err(Error::new(
                "timed clock or application guarantee",
                status::UNSUPPORTED,
            ));
        }
        let rt: &'r Runtime = runtime;
        let caps = rt.inputs(profile)?;
        let items = plan["inputs"]
            .as_array()
            .ok_or(Error::invalid("timed plan"))?;
        let epoch = rt.status()?["sessionEpoch"]
            .as_u64()
            .ok_or(Error::invalid("epoch"))?;
        let map = if items.iter().any(|i| i["kind"] == 1) {
            rt.actions(profile)?
        } else {
            Json::Null
        };
        let guard = Guard {
            epoch,
            revision: map["revision"].as_u64().unwrap_or_default(),
        };
        let mut inputs = Vec::with_capacity(items.len());
        let mut results = Vec::with_capacity(items.len());
        for (idx, item) in items.iter().enumerate() {
            check()?;
            let kind = InputKind::try_from(integer(item, "kind") as i32)?;
            let op = Operation::try_from(integer(item, "operation") as i32)?;
            let enabled = match kind {
                InputKind::Semantic => caps.semantic,
                InputKind::Keyboard => caps.keyboard,
                InputKind::Pointer => caps.pointer,
                InputKind::Gamepad => caps.gamepad,
                InputKind::Text => caps.text,
                InputKind::Cleanup => true,
            };
            if !enabled {
                return Err(Error::new("timed capability", status::UNSUPPORTED));
            }
            let target = item["target"]
                .as_str()
                .ok_or(Error::invalid("timed target"))?;
            let mut input = Input::new(kind, op, target);
            if kind == InputKind::Semantic && op != Operation::Release {
                let action = map["actions"]
                    .as_array()
                    .and_then(|a| a.iter().find(|a| a["id"] == target))
                    .ok_or(Error::new("timed action", status::UNSUPPORTED))?;
                let declared = integer(item, "semanticValueType") as usize;
                let ty = &action["valueType"];
                if declared != 0 && ty != ["", "button", "axis1d", "vector2", "text"][declared]
                    || op == Operation::Set && ty == "text" && declared != 4
                    || op == Operation::Press && ty != "button"
                {
                    return Err(Error::invalid("timed semantic value type"));
                }
                if action["requiresConfirmation"] == true {
                    if !confirm(action) {
                        return Err(Error::new("timed confirmation", status::REJECTED));
                    }
                    input.confirmed = true;
                }
            }
            check()?;
            input.sensitive = item["sensitive"] == true;
            input.value = if input.sensitive {
                secret(
                    item["secretKey"]
                        .as_str()
                        .ok_or(Error::invalid("timed reference"))?,
                )
                .ok_or(Error::invalid("timed secret"))?
            } else {
                item["value"].clone()
            };
            input.device = integer(item, "deviceIndex") as i32;
            input.x = item["x"].as_f64().unwrap_or_default();
            input.y = item["y"].as_f64().unwrap_or_default();
            input.lease_ms = integer(item, "leaseMilliseconds") as u32;
            rt.validate_input(&input, profile, guard)
                .map_err(|_| Error::invalid("timed payload"))?;
            let offset = integer(item, "offsetMilliseconds");
            inputs.push((offset, input));
            results.push(
                json!({"index":idx,"scheduledMilliseconds":offset,"sentMilliseconds":null,
                "requestId":null,"resultReceivedMilliseconds":null,"hostAppliedMilliseconds":null,
                "succeeded":null,"errorCode":null}),
            );
        }
        check()?;
        if rt.status()?["sessionEpoch"] != epoch {
            return Err(Error::new("timed epoch", status::REJECTED));
        }
        let owner = rt.input_session(profile)?;
        let mut driver = Driver {
            owner,
            guard,
            start: Instant::now(),
            pending: VecDeque::new(),
            ids: HashSet::new(),
            results,
            unresolved: false,
        };
        let mut step = || {
            std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| pump(rt)))
                .unwrap_or_else(|_| Err(Error::new("timed pump", status::FAILED)))
        };
        let mut outcome = driver.execute(&inputs, plan, cancelled, &mut step);
        let (clean, neutral) = driver
            .cleanup(integer(plan, "cleanupTimeoutMilliseconds"), &mut step)
            .unwrap_or((false, false));
        if outcome.0 == 0 && !neutral {
            outcome = (1, Some("cleanup-unconfirmed"));
        }
        let data = json!({"schemaVersion":1,"result":{
            "outcome":outcome.0,"failureCode":outcome.1,"cleanupSucceeded":clean,"neutralConfirmed":neutral,
            "clock":0,"simulationScope":null,"applicationTimingConfirmed":false,
            "maxLatenessMilliseconds":plan["maxLatenessMilliseconds"],
            "executionTimeoutMilliseconds":plan["executionTimeoutMilliseconds"],
            "cleanupTimeoutMilliseconds":plan["cleanupTimeoutMilliseconds"],"inputs":driver.results
        }});
        TimedResult::parse(&data.to_string())
    }
}
fn integer(value: &Json, key: &str) -> u64 {
    value[key].as_u64().unwrap_or_default()
}
fn ms(start: Instant) -> f64 {
    start.elapsed().as_secs_f64() * 1000.
}
type Outcome = (u8, Option<&'static str>);
struct Driver<'r> {
    owner: InputSession<'r>,
    guard: Guard,
    start: Instant,
    pending: VecDeque<(usize, u64)>,
    ids: HashSet<u64>,
    results: Vec<Json>,
    unresolved: bool,
}
impl Driver<'_> {
    fn health(&self) -> std::result::Result<(), &'static str> {
        match self.owner.health() {
            Ok((epoch, _)) if epoch != self.guard.epoch => Err("lifecycle-source-changed"),
            Ok((_, true)) => Err("lease-expired-before-release"),
            Ok(_) => Ok(()),
            Err(_) => Err("host-health-failed"),
        }
    }

    fn poll(&mut self) -> Result<(bool, bool)> {
        let (mut ready, mut failed) = (false, false);
        for _ in 0..self.pending.len().min(32) {
            let (i, id) = self.pending[0];
            let result = self.owner.poll(id)?;
            self.pending.pop_front();
            if let Some(result) = result {
                let event = &mut self.results[i];
                event["resultReceivedMilliseconds"] = ms(self.start).into();
                event["succeeded"] = result["succeeded"].clone();
                event["errorCode"] = result["errorCode"].clone();
                ready = true;
                failed |= result["succeeded"] != true;
            } else {
                self.pending.push_back((i, id));
            }
        }
        Ok((ready, failed))
    }

    fn execute(
        &mut self,
        inputs: &[(u64, Input<'_>)],
        plan: &Json,
        cancelled: impl Fn() -> bool,
        pump: &mut impl FnMut() -> Result<()>,
    ) -> Outcome {
        let start = self.start;
        let timeout = integer(plan, "executionTimeoutMilliseconds") as f64;
        let late = integer(plan, "maxLatenessMilliseconds") as f64;
        let duration = integer(plan, "durationMilliseconds") as f64;
        let boundary = |now: f64| {
            if cancelled() {
                Some((2, Some("caller-cancelled")))
            } else if now >= timeout {
                Some((3, Some("execution-timeout")))
            } else {
                None
            }
        };
        let mut index = 0;
        loop {
            if let Some(stop) = boundary(ms(start)) {
                return stop;
            }
            if let Err(reason) = self.health() {
                return (1, Some(reason));
            }
            // Never poll between sends at an equal offset.
            while let Some((offset, input)) = inputs.get(index) {
                if ms(start) < *offset as f64 {
                    break;
                }
                let mut stop = None;
                let sent = self.owner.send_checked(input, Some(self.guard), || {
                    let now = ms(start);
                    stop = boundary(now);
                    if stop.is_none() && now - *offset as f64 > late {
                        stop = Some((4, Some("max-lateness-exceeded")));
                    }
                    if stop.is_some() {
                        return Err(Error::invalid("timed boundary"));
                    }
                    self.results[index]["sentMilliseconds"] = now.into();
                    Ok(())
                });
                if let Some(stop) = stop {
                    return stop;
                }
                let Ok(id) = sent else {
                    self.unresolved = true;
                    return (1, Some("host-rejected-or-failed"));
                };
                if !self.ids.insert(id) {
                    self.unresolved = true;
                    return (1, Some("host-or-clock-exception"));
                }
                self.results[index]["requestId"] = id.to_string().into();
                self.pending.push_back((index, id));
                index += 1;
            }
            if pump().is_err() {
                return (1, Some("host-or-clock-exception"));
            }
            let polled = self.poll();
            if let Some(stop) = boundary(ms(start)) {
                return stop;
            }
            let Ok((ready, failed)) = polled else {
                return (1, Some("host-or-clock-exception"));
            };
            if failed {
                return (1, Some("host-rejected-or-failed"));
            }
            if let Err(reason) = self.health() {
                return (1, Some(reason));
            }
            let now = ms(start);
            if let Some(stop) = boundary(now) {
                return stop;
            }
            if index == inputs.len() && self.pending.is_empty() && now >= duration {
                return (0, None);
            }
            if !ready
                && inputs
                    .get(index)
                    .is_none_or(|(offset, _)| now < *offset as f64)
            {
                thread::sleep(Duration::from_millis(1));
            }
        }
    }

    fn cleanup(
        &mut self,
        timeout: u64,
        pump: &mut impl FnMut() -> Result<()>,
    ) -> Result<(bool, bool)> {
        let start = Instant::now();
        let within = || start.elapsed() < Duration::from_millis(timeout);
        let mut repeat = !self.pending.is_empty();
        let release = Input::new(InputKind::Cleanup, Operation::ReleaseAll, "");
        loop {
            let id = self.owner.send(&release, None)?;
            if !self.ids.insert(id) {
                return Ok((false, false));
            }
            let mut acknowledged = false;
            while within() {
                pump()?;
                let (ready, _) = self.poll()?;
                if !within() {
                    break;
                }
                if !acknowledged && let Some(event) = self.owner.poll(id)? {
                    if event["succeeded"] != true || !within() {
                        break;
                    }
                    acknowledged = true;
                }
                if self.pending.is_empty() && acknowledged {
                    if repeat {
                        break;
                    }
                    let empty = self.owner.state()?["held"]
                        .as_array()
                        .is_some_and(Vec::is_empty);
                    return Ok((
                        true,
                        !self.unresolved && empty && self.health().is_ok() && within(),
                    ));
                }
                if !ready {
                    thread::sleep(Duration::from_millis(1));
                }
            }
            if !acknowledged || !repeat || !self.pending.is_empty() || !within() {
                return Ok((acknowledged, false));
            }
            // An older request may have taken effect after the first cleanup.
            repeat = false;
        }
    }
}
