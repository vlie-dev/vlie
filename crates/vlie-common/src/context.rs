// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! On whose behalf a thread works.
//!
//! A process can serve several callers at once, as the daemon serves several
//! editors. Whoever serves a caller [enters](Context::enter) a [`Context`] of
//! its choice, and code below it that hands work to another thread hands the
//! context along, with [`carry`] for a closure or [`adopt`] for a thread that
//! serves one caller all its life. What the context holds is the affair of
//! whoever made it, so the layers in between needn't know.

use std::any::Any;
use std::cell::RefCell;
use std::sync::Arc;
use std::sync::Weak;

use parking_lot::Mutex;

thread_local! {
    static CURRENT: RefCell<Option<Context>> = const { RefCell::new(None) };
}

/// A value the threads that work for one caller share.
#[derive(Clone, Debug)]
pub struct Context(Arc<dyn Any + Send + Sync>);

impl Context {
    /// The context that holds `value`.
    pub fn new<T: Any + Send + Sync>(value: Arc<T>) -> Self {
        Self(value)
    }

    /// The value, when it is a `T`.
    #[must_use]
    pub fn get<T: Any + Send + Sync>(self) -> Option<Arc<T>> {
        self.0.downcast().ok()
    }

    /// Makes the calling thread work in this context until the guard drops.
    #[must_use]
    pub fn enter(self) -> Entered {
        enter(Some(self))
    }
}

/// The context the calling thread works in, if any.
#[must_use]
pub fn current() -> Option<Context> {
    CURRENT.with_borrow(Clone::clone)
}

/// Makes the calling thread work in `context` until it ends or enters another.
pub fn adopt(context: Option<Context>) {
    CURRENT.set(context);
}

/// Does `work` for no caller, such as logging what concerns the process alone
/// while the thread works for one.
pub fn without<R>(work: impl FnOnce() -> R) -> R {
    let _entered = enter(None);
    work()
}

/// `work`, which runs in the calling thread's context and current tracing span
/// on whichever thread runs it.
pub fn carry<R>(work: impl FnOnce() -> R) -> impl FnOnce() -> R {
    let context = current();
    let span = tracing::Span::current();
    move || {
        let _entered = enter(context);
        let _span = span.enter();
        work()
    }
}

thread_local! {
    static TASKS: RefCell<Option<tokio::sync::watch::Receiver<()>>> = const { RefCell::new(None) };
}

/// Restores the previous session task lifetime when a writer turn ends.
pub struct TaskScope(Option<tokio::sync::watch::Receiver<()>>);

/// Carry the session's task lifetime to its serialized workspace writer.
pub fn carry_tasks() -> impl FnOnce() -> TaskScope {
    let tasks = TASKS.with_borrow(Clone::clone);
    move || TaskScope(TASKS.replace(tasks))
}

impl Drop for TaskScope {
    fn drop(&mut self) {
        TASKS.set(self.0.take());
    }
}

/// Bind detached tasks to the lifetime of a session, even when it uses a
/// runtime shared with other sessions.
pub async fn scope_tasks<T>(future: impl Future<Output = T>) -> T {
    let (end, tasks) = tokio::sync::watch::channel(());
    let mut future = std::pin::pin!(future);
    let result = std::future::poll_fn(|cx| {
        let _scope = TaskScope(TASKS.replace(Some(tasks.clone())));
        future.as_mut().poll(cx)
    })
    .await;
    drop(end);
    result
}

/// Spawn a session task, restoring its caller's context on each poll and
/// cancelling it when the session ends on a shared runtime.
pub fn spawn(future: impl Future<Output = ()> + Send + 'static) -> tokio::task::JoinHandle<()> {
    let context = current();
    let tasks = TASKS.with_borrow(Clone::clone);
    tokio::spawn(async move {
        let mut future = std::pin::pin!(future);
        let scoped = std::future::poll_fn(|cx| {
            let _entered = enter(context.clone());
            let _scope = TaskScope(TASKS.replace(tasks.clone()));
            future.as_mut().poll(cx)
        });
        if let Some(mut end) = tasks.clone() {
            tokio::select! {
                biased;
                _ = end.changed() => {},
                () = scoped => {},
            }
        } else {
            scoped.await;
        }
    })
}

fn enter(context: Option<Context>) -> Entered {
    Entered(CURRENT.replace(context))
}

/// A thread's stay in a [`Context`], with the one it was in before.
#[derive(Debug)]
pub struct Entered(Option<Context>);

impl Drop for Entered {
    fn drop(&mut self) {
        CURRENT.set(self.0.take());
    }
}

/// Something to be done once for each caller the process serves, though what
/// calls for it is found once for all of them, as a broken file in a memo they
/// share. Work outside every context counts as one caller.
#[derive(Debug, Default)]
pub struct OncePerContext(Mutex<Done>);

#[derive(Debug, Default)]
struct Done {
    outside: bool,
    /// Weak, so this keeps nothing of a caller that is gone.
    contexts: Vec<Weak<dyn Any + Send + Sync>>,
}

impl OncePerContext {
    /// Whether this is the first call in the calling thread's context.
    pub fn is_first(&self) -> bool {
        let mut done = self.0.lock();
        let Some(Context(context)) = current() else {
            return !std::mem::replace(&mut done.outside, true);
        };
        let context = Arc::downgrade(&context);
        if done.contexts.iter().any(|known| known.ptr_eq(&context)) {
            return false;
        }
        done.contexts.retain(|known| known.strong_count() > 0);
        done.contexts.push(context);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn here() -> Option<u32> {
        current()?.get::<u32>().map(|value| *value)
    }

    #[test]
    fn work_for_no_caller_ends_back_in_the_callers_context() {
        let _entered = Context::new(Arc::new(7_u32)).enter();
        assert_eq!(without(here), None);
        assert_eq!(here(), Some(7));
    }

    #[tokio::test]
    async fn ending_a_session_cancels_only_its_detached_tasks() {
        let other = spawn(std::future::pending());
        let mut task = None;
        scope_tasks(async {
            let (started, waiting) = tokio::sync::oneshot::channel();
            task = Some({
                let _entered = Context::new(Arc::new(9_u32)).enter();
                spawn(async move {
                    assert_eq!(here(), Some(9));
                    started.send(()).unwrap();
                    std::future::pending::<()>().await;
                })
            });
            waiting.await.unwrap();
        })
        .await;
        let task = task.unwrap();
        tokio::time::timeout(std::time::Duration::from_secs(2), task)
            .await
            .unwrap()
            .unwrap();
        assert!(!other.is_finished());
        assert_eq!(here(), None);
        other.abort();
    }

    #[test]
    fn a_context_lasts_as_long_as_its_guard_and_nests() {
        assert_eq!(here(), None);
        let outer = Context::new(Arc::new(1_u32)).enter();
        {
            let _inner = Context::new(Arc::new(2_u32)).enter();
            assert_eq!(here(), Some(2));
        }
        assert_eq!(here(), Some(1));
        assert!(current().unwrap().get::<String>().is_none());
        drop(outer);
        assert_eq!(here(), None);
    }

    #[test]
    fn each_context_is_first_once() {
        let once = OncePerContext::default();
        let (one, other) = (Context::new(Arc::new(1_u32)), Context::new(Arc::new(1_u32)));
        for context in [&one, &other] {
            let _entered = context.clone().enter();
            assert!(once.is_first());
            assert!(!once.is_first());
        }
        assert!(once.is_first(), "outside them");
        assert!(!once.is_first());
        drop(one);
        let _entered = Context::new(Arc::new(3_u32)).enter();
        assert!(once.is_first());
        assert_eq!(once.0.lock().contexts.len(), 2, "one that ended is dropped");
    }

    #[test]
    fn carried_work_runs_in_the_context_it_was_handed_over_in() {
        let work = {
            let _entered = Context::new(Arc::new(7_u32)).enter();
            carry(here)
        };
        let seen = std::thread::spawn(|| (work(), here())).join().unwrap();
        assert_eq!(seen, (Some(7), None));
    }
}
