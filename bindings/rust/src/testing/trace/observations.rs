use super::*;
use crate::Subscription;

enum Cursor<'a> {
    Local(&'a Context, Profile, Subscription<'a>),
    Remote(RemoteSubscription),
}

struct Interval {
    writer: Weak<Writer>,
    id: String,
    broken: bool,
}
impl Interval {
    fn writer(&self) -> Result<Rc<Writer>> {
        let writer = self
            .writer
            .upgrade()
            .ok_or(Error::invalid("trace dropped"))?;
        writer.check_open()?;
        Ok(writer)
    }
}
impl Drop for Interval {
    fn drop(&mut self) {
        if let Some(writer) = self.writer.upgrade() {
            let _ =
                writer.write(json!({"op":"observeInterval","kind":"release","intervalId":self.id}));
        }
    }
}

/// Dedicated Observe cursor. Call poll explicitly at operation boundaries.
/// Reading a snapshot does not advance the cursor or infer continuity.
/// Dropping this handle releases only its own subscription.
pub struct TraceObservations<'a> {
    cursor: Cursor<'a>,
    interval: Interval,
}

impl Trace {
    pub fn watch_observations<'a>(
        &mut self,
        step: &str,
        reason: &str,
        host: &'a Context,
    ) -> Result<TraceObservations<'a>> {
        watch_local(&self.writer, step, reason, host, self.profile)
    }

    /// Use a dedicated connection. Its host-selected profile must match the trace.
    pub fn watch_remote(
        &mut self,
        step: &str,
        reason: &str,
        client: Client,
        wait: &Wait,
    ) -> Result<TraceObservations<'static>> {
        self.writer.check_open()?;
        TraceObservations::start(
            &self.writer,
            step,
            reason,
            client.subscribe(wait).map(Cursor::Remote),
        )
    }
}

fn watch_local<'a>(
    writer: &Rc<Writer>,
    step: &str,
    reason: &str,
    host: &'a Context,
    profile: Profile,
) -> Result<TraceObservations<'a>> {
    writer.check_open()?;
    let cursor = host
        .subscribe(profile, true)
        .map(|s| Cursor::Local(host, profile, s));
    TraceObservations::start(writer, step, reason, cursor)
}

fn checked(report: Report) -> Result<Json> {
    let data = report.into_json();
    if data["availability"] != "available" {
        let mut error = Error::new("trace observation", status::UNCONFIRMED);
        error.details = data;
        return Err(error);
    }
    Ok(data)
}

impl<'a> TraceObservations<'a> {
    fn start(
        writer: &Rc<Writer>,
        step: &str,
        reason: &str,
        cursor: Result<Cursor<'a>>,
    ) -> Result<Self> {
        let initial = cursor.as_ref().ok().map(|c| match c {
            Cursor::Local(_, _, s) => &s.initial,
            Cursor::Remote(s) => &s.initial,
        });
        let receipt = writer.write(json!({"op":"observeInterval","kind":"start","stepId":step,
            "reason":reason,"data":initial}));
        let cursor = cursor?;
        let data = checked(receipt?)?;
        let id = data["intervalId"]
            .as_str()
            .ok_or(Error::invalid("trace interval"))?
            .to_owned();
        Ok(Self {
            cursor,
            interval: Interval {
                writer: Rc::downgrade(writer),
                id,
                broken: false,
            },
        })
    }

    pub fn interval_id(&self) -> &str {
        &self.interval.id
    }

    /// Returns the number of received changes. After a missing interval, a
    /// poll repeats the recorded reason without advancing the host cursor.
    pub fn poll(&mut self, step: &str, reason: &str, wait: &Wait) -> Result<u64> {
        let writer = self.interval.writer()?;
        let data = if self.interval.broken {
            Ok(Json::Null)
        } else {
            Deadline::new(wait).and_then(|_| match &mut self.cursor {
                Cursor::Local(_, _, s) => s.poll(),
                Cursor::Remote(s) => s.poll(wait),
            })
        };
        let result = self
            .save(&writer, "poll", step, reason, data)
            .and_then(|r| {
                r["changes"]
                    .as_u64()
                    .ok_or(Error::invalid("trace change count"))
            });
        if result.is_err() {
            self.interval.broken = true;
        }
        result
    }

    pub fn snapshot(&self, step: &str, reason: &str, wait: &Wait) -> Result<()> {
        let writer = self.interval.writer()?;
        let data = Deadline::new(wait).and_then(|_| match &self.cursor {
            Cursor::Local(host, profile, _) => host.observations(*profile, true),
            Cursor::Remote(s) => s.client()?.observe(wait),
        });
        self.save(&writer, "snapshot", step, reason, data).map(drop)
    }

    fn save(
        &self,
        writer: &Writer,
        kind: &str,
        step: &str,
        reason: &str,
        data: Result<Json>,
    ) -> Result<Json> {
        let receipt = writer.write(json!({"op":"observeInterval","kind":kind,
            "intervalId":self.interval.id,"stepId":step,"reason":reason,"data":data.as_ref().ok()}));
        // Preserve transport/cancellation errors even on a secondary storage failure.
        data?;
        checked(receipt?)
    }

    /// Starts a new interval. A lost remote connection requires watch_remote
    /// with a fresh client. Earlier missing changes stay missing in the trace.
    pub fn resubscribe(self, step: &str, reason: &str, wait: &Wait) -> Result<Self> {
        let writer = self.interval.writer()?;
        drop(self.interval);
        match self.cursor {
            Cursor::Local(host, profile, s) => {
                drop(s);
                watch_local(&writer, step, reason, host, profile)
            }
            Cursor::Remote(s) => {
                let deadline = Deadline::new(wait)?;
                let cursor = s
                    .close(&deadline.remaining()?)
                    .and_then(|c| c.subscribe(&deadline.remaining()?));
                Self::start(&writer, step, reason, cursor.map(Cursor::Remote))
            }
        }
    }
}
