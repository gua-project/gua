use crate::{Context, Error, Json, Result, Runtime, ffi::*, support::*};

#[derive(Debug, Clone, Copy)]
pub struct ClockStep {
    pub delta_ms: f64,
    pub final_step: bool,
    pub generation: u64,
}

struct Timer<'a> {
    id: u64,
    generation: u64,
    pending: bool,
    due: f64,
    interval: Option<f64>,
    run: Box<dyn FnMut() + 'a>,
}

/// Keep the same clock in the game loop. The native context owns time, this
/// handle owns only Rust schedules. Callbacks always run after returning from C.
pub struct Clock<'a> {
    context: &'a Context,
    timers: Vec<Timer<'a>>,
    next: u64,
}

impl Runtime {
    /// Opt in only once the unscaled host loop drains steps even while paused.
    pub fn enable_clock(&self, enabled: bool) {
        unsafe { gua_runtime_set_virtual_clock_enabled(self.rt(), enabled.into()) }
    }
}
impl Context {
    pub fn clock(&self) -> Clock<'_> {
        Clock {
            context: self,
            timers: Vec::new(),
            next: 0,
        }
    }
}

fn next_time(now: f64, delta: f64) -> Result<f64> {
    let t = now + delta;
    if !t.is_finite() || delta < 0. || (delta > 0. && t <= now) {
        return Err(Error::invalid("unrepresentable clock interval"));
    }
    Ok(t)
}
impl<'a> Clock<'a> {
    pub fn status(&self) -> Result<Json> {
        read(|p, n| unsafe {
            host_call!(
                self.context,
                gua_clock_copy_status_json,
                gua_runtime_clock_copy_status_json,
                p,
                n
            )
        })
    }
    fn state(&self) -> Result<gua_clock_status_t> {
        let mut s = gua_clock_status_t {
            struct_size: size_of::<gua_clock_status_t>() as _,
            ..Default::default()
        };
        ok("clock status", unsafe {
            host_call!(
                self.context,
                gua_clock_get_status,
                gua_runtime_clock_get_status,
                &mut s
            )
        })?;
        Ok(s)
    }
    pub fn install(&self, initial_ms: f64, step_ms: f64) -> Result<()> {
        ok("clock install", unsafe {
            host_call!(
                self.context,
                gua_clock_install,
                gua_runtime_clock_install,
                initial_ms,
                step_ms
            )
        })
    }
    pub fn pause(&self) -> Result<()> {
        ok("clock pause", unsafe {
            host_call!(self.context, gua_clock_pause, gua_runtime_clock_pause)
        })
    }
    pub fn resume(&self) -> Result<()> {
        ok("clock resume", unsafe {
            host_call!(self.context, gua_clock_resume, gua_runtime_clock_resume)
        })
    }
    pub fn advance(&self, ms: f64) -> Result<()> {
        ok("clock advance", unsafe {
            host_call!(
                self.context,
                gua_clock_advance,
                gua_runtime_clock_advance,
                ms
            )
        })
    }
    pub fn run_for(&self, ms: f64, step: Option<f64>) -> Result<()> {
        if step.is_some_and(|s| s <= 0.) {
            return Err(Error::invalid("step"));
        }
        let step = match step {
            Some(step) => step,
            None => self.state()?.default_step_ms,
        };
        ok("clock run", unsafe {
            host_call!(
                self.context,
                gua_clock_run_for,
                gua_runtime_clock_run_for,
                ms,
                step
            )
        })
    }
    pub fn schedule(
        &mut self,
        delay_ms: f64,
        interval_ms: Option<f64>,
        callback: impl FnMut() + 'a,
    ) -> Result<u64> {
        let s = self.state()?;
        let due = next_time(if s.installed != 0 { s.now_ms } else { 0. }, delay_ms)?;
        if let Some(interval) = interval_ms {
            if interval <= 0. {
                return Err(Error::invalid("repeat interval"));
            }
            next_time(due, interval)?;
        }
        self.next = self
            .next
            .checked_add(1)
            .ok_or(Error::invalid("schedule id"))?;
        self.timers.push(Timer {
            id: self.next,
            generation: s.generation,
            pending: s.installed == 0,
            due,
            interval: interval_ms,
            run: Box::new(callback),
        });
        Ok(self.next)
    }
    pub fn cancel(&mut self, id: u64) {
        self.timers.retain(|t| t.id != id);
    }
    /// Drain queued native work before publishing the frame which acknowledges it.
    pub fn drain(&mut self, mut tick: impl FnMut(ClockStep)) -> Result<usize> {
        let s = self.state()?;
        self.timers.retain(|t| {
            t.generation == s.generation
                || (t.pending
                    && s.installed != 0
                    && t.generation.checked_add(1) == Some(s.generation))
        });
        if s.installed == 0 {
            return Ok(0);
        }
        for timer in self.timers.iter_mut().filter(|t| t.pending) {
            timer.due = next_time(s.now_ms, timer.due)?;
            timer.generation = s.generation;
            timer.pending = false;
        }
        let mut count = 0;
        let mut callbacks = 0;
        let mut step = gua_clock_step_t {
            struct_size: size_of::<gua_clock_step_t>() as _,
            ..Default::default()
        };
        while unsafe {
            host_call!(
                self.context,
                gua_clock_consume_step,
                gua_runtime_clock_consume_step,
                &mut step
            )
        } != 0
        {
            let s = self.state()?;
            if s.generation != step.generation {
                return Err(Error::new("clock reset", -3));
            }
            self.timers.retain(|t| t.generation == step.generation);
            while let Some(i) = self
                .timers
                .iter()
                .enumerate()
                .filter(|(_, t)| t.due <= s.now_ms)
                .min_by(|(_, a), (_, b)| a.due.total_cmp(&b.due).then(a.id.cmp(&b.id)))
                .map(|(i, _)| i)
            {
                callbacks += 1;
                if callbacks > 1_000_000 {
                    self.timers.clear();
                    return Err(Error::new("clock execution limit", -4));
                }
                let mut timer = self.timers.swap_remove(i);
                (timer.run)();
                if self.state()?.generation != s.generation {
                    return Err(Error::new("clock reset", -3));
                }
                if let Some(interval) = timer.interval {
                    timer.due = next_time(timer.due, interval)?;
                    self.timers.push(timer);
                }
            }
            tick(ClockStep {
                delta_ms: step.delta_ms,
                final_step: step.final_step != 0,
                generation: step.generation,
            });
            count += 1;
        }
        Ok(count)
    }
}
