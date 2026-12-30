// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What an unwind that ended a check was: a gold mismatch, or a panic with
//! its message and place.

use std::any::Any;
use std::cell::RefCell;
use std::sync::Once;

/// A panic as the hook saw it. The payload an unwind carries has no place.
struct SeenPanic {
    message: String,
    place: String,
}

thread_local! {
    static LAST_PANIC: RefCell<Option<SeenPanic>> = const { RefCell::new(None) };
}

/// Keeps the place of each thread's last panic from now on, for [`describe`].
/// The previous panic hook still runs.
pub(crate) fn record_panics() {
    static RECORDING: Once = Once::new();
    RECORDING.call_once(|| {
        let previous = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            let seen = message(info.payload())
                .zip(info.location())
                .map(|(message, place)| SeenPanic {
                    message,
                    place: place.to_string(),
                });
            LAST_PANIC.with(|last| *last.borrow_mut() = seen);
            previous(info);
        }));
    });
}

/// Whether `unwind` is `expect_test`'s snapshot mismatch. It prints the diff
/// itself and unwinds with `()`, past the panic hook.
pub(crate) fn is_gold_mismatch(unwind: &(dyn Any + Send)) -> bool {
    unwind.is::<()>()
}

/// Says how `subject` ended with `unwind`, which the current thread raised.
pub(crate) fn describe(subject: &str, unwind: &(dyn Any + Send)) -> String {
    if is_gold_mismatch(unwind) {
        return "the gold file differs; its diff is printed above".to_owned();
    }
    let Some(message) = message(unwind) else {
        return format!("{subject} panicked with no message");
    };
    // An unwind raised without the hook, or on another thread, isn't the one
    // recorded here.
    let place = LAST_PANIC.with(|last| {
        last.borrow()
            .as_ref()
            .filter(|seen| seen.message == message)
            .map(|seen| seen.place.clone())
    });
    match place {
        Some(place) => format!("{subject} panicked at {place}:\n{message}"),
        None => format!("{subject} panicked: {message}"),
    }
}

fn message(payload: &(dyn Any + Send)) -> Option<String> {
    payload
        .downcast_ref::<String>()
        .cloned()
        .or_else(|| payload.downcast_ref::<&str>().map(|s| (*s).to_owned()))
        .or_else(|| {
            payload
                .downcast_ref::<salsa::Cancelled>()
                .map(|cancelled| format!("a query was {cancelled}"))
        })
}
