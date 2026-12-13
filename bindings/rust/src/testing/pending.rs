use super::*;
use std::{
    future::Future,
    pin::Pin,
    sync::atomic::{AtomicBool, Ordering},
    task::{Context as TaskContext, Poll, Waker},
    thread,
};

struct Token(NonNull<gua_testing_cancel_t>, AtomicBool);
// SAFETY: the one permitted concurrent call is cancel_request. Arc keeps the
// token alive until every operation and caller has finished.
unsafe impl Send for Token {}
unsafe impl Sync for Token {}
impl Drop for Token {
    fn drop(&mut self) {
        unsafe { gua_testing_cancel_destroy(self.0.as_ptr()) }
    }
}

/// Shared, one-shot cancellation. Cancelling a dispatched operation cannot
/// undo its effects. Inspect hostConfirmed and sideEffectsUnknown on failure.
#[derive(Clone)]
pub struct CancelToken(Arc<Token>);
impl CancelToken {
    pub fn new() -> Result<Self> {
        check_build()?;
        let raw = NonNull::new(unsafe { gua_testing_cancel_create() })
            .ok_or(Error::new("cancel token", status::INTERNAL))?;
        Ok(Self(Arc::new(Token(raw, AtomicBool::new(false)))))
    }
    pub(super) fn raw(&self) -> *const gua_testing_cancel_t {
        self.0.0.as_ptr()
    }
    pub fn cancel(&self) {
        if !self.0.1.swap(true, Ordering::SeqCst) {
            unsafe { gua_testing_cancel_request(self.0.0.as_ptr()) }
        }
    }
    pub fn is_cancelled(&self) -> bool {
        self.0.1.load(Ordering::SeqCst)
    }
}

struct State<T> {
    result: Option<Result<T>>,
    waker: Option<Waker>,
}

/// A running command. Await with any executor or use join on another thread.
/// Drop cancels the token (including a caller-supplied one) and waits for the
/// worker, including bounded input cleanup. No detached native call can race
/// client destruction.
#[must_use]
pub struct Pending<T = Report> {
    state: Arc<Mutex<State<T>>>,
    worker: Option<thread::JoinHandle<()>>,
    cancel: CancelToken,
}
impl<T> Pending<T> {
    pub fn cancel(&self) {
        self.cancel.cancel()
    }
    pub fn is_finished(&self) -> bool {
        self.state.lock().unwrap().result.is_some()
    }
    fn finish(&mut self) {
        if let Some(worker) = self.worker.take() {
            // A custom waker is allowed to synchronously poll or drop us.
            if worker.thread().id() != thread::current().id() {
                let _ = worker.join();
            }
        }
    }
    pub fn join(mut self) -> Result<T> {
        self.finish();
        self.state
            .lock()
            .unwrap()
            .result
            .take()
            .unwrap_or_else(|| Err(Error::new("worker", status::INTERNAL)))
    }
}
impl<T> Future for Pending<T> {
    type Output = Result<T>;
    fn poll(mut self: Pin<&mut Self>, cx: &mut TaskContext<'_>) -> Poll<Self::Output> {
        let result = {
            let mut state = self.state.lock().unwrap();
            if let Some(result) = state.result.take() {
                result
            } else {
                state.waker = Some(cx.waker().clone());
                return Poll::Pending;
            }
        };
        self.finish();
        Poll::Ready(result)
    }
}
impl<T> Drop for Pending<T> {
    fn drop(&mut self) {
        if self.worker.is_some() {
            if !self.is_finished() {
                self.cancel();
            }
            self.finish();
        }
    }
}
impl Client {
    /// Run any synchronous Testing operation as a Future. Use the supplied
    /// wait for every operation and keep user callbacks bounded: dropping the
    /// Future requests cancellation then joins the worker.
    pub fn background<T: Send + 'static>(
        &self,
        wait: &Wait,
        command: impl FnOnce(Client, &Wait) -> Result<T> + Send + 'static,
    ) -> Result<Pending<T>> {
        let cancel = match &wait.cancel {
            Some(token) => token.clone(),
            None => CancelToken::new()?,
        };
        let wait = wait.clone().cancelling(&cancel);
        let state = Arc::new(Mutex::new(State {
            result: None,
            waker: None,
        }));
        let output = state.clone();
        let client = Self(self.0.clone());
        let worker = thread::Builder::new()
            .name("gua-testing".into())
            .spawn(move || {
                let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    command(client, &wait)
                }))
                .unwrap_or_else(|_| Err(Error::new("worker", status::INTERNAL)));
                let wake = {
                    let mut state = output.lock().unwrap();
                    state.result = Some(result);
                    state.waker.take()
                };
                if let Some(waker) = wake {
                    waker.wake();
                }
            })
            .map_err(|_| Error::new("start worker", status::INTERNAL))?;
        Ok(Pending {
            state,
            worker: Some(worker),
            cancel,
        })
    }
}
