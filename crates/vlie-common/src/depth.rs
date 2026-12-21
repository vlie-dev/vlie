// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! One recursion budget per thread, shared by every recursive analysis walk.
//!
//! The parser, HIR lowering and the control-flow builder each recurse once per
//! level of source nesting, and they run nested inside each other on the same
//! thread: a Salsa query that lowers a body may parse, and a CFG build may
//! lower. A stack overflow kills the process, so no catch can contain it
//! (REQ-9889). One counter for the thread bounds what all of them spend on the
//! one stack they share; a counter per walk would let each stay under its own
//! limit while together they overflow.
//!
//! A walk calls [`enter`] once per level. While the returned guard lives, the
//! level counts; dropping it, by return or by unwinding, gives it back. When
//! [`enter`] returns `None` the walk stops descending, produces its own error
//! value, and reports an internal-limit diagnostic.

use std::cell::Cell;

/// The deepest nesting a walk may reach on one thread.
///
/// Every level costs one frame of the walk that entered it, and frames differ
/// in size between walks and between debug and release builds, so the limit
/// is set from the deepest real code the corpus holds with room to spare, not
/// from a frame-size calculation.
pub const MAX_DEPTH: u32 = 2_000;

thread_local! {
    static DEPTH: Cell<u32> = const { Cell::new(0) };
}

/// One level of recursion, held for as long as the walk is inside it.
#[must_use = "the level is given back when the guard drops"]
#[derive(Debug)]
pub struct DepthGuard {
    _private: (),
}

impl Drop for DepthGuard {
    fn drop(&mut self) {
        DEPTH.with(|depth| depth.set(depth.get().saturating_sub(1)));
    }
}

/// Take one level of the thread's recursion budget, or `None` when the thread
/// is already [`MAX_DEPTH`] levels deep.
pub fn enter() -> Option<DepthGuard> {
    DEPTH.with(|depth| {
        let current = depth.get();
        if current >= MAX_DEPTH {
            return None;
        }
        depth.set(current + 1);
        Some(DepthGuard { _private: () })
    })
}

/// The stack, in MiB, of every thread that runs analysis when
/// `VLIE_STACK_SIZE` doesn't set one. [`MAX_DEPTH`] levels of the deepest
/// walk, the parser inside lowering inside flow analysis in a debug build,
/// fit in it with room to spare. The reservation is virtual and committed
/// as the stack grows, on Linux and macOS alike, so it costs address space,
/// not memory.
pub const DEFAULT_STACK_MIB: usize = 256;

/// The smallest stack, in MiB, `VLIE_STACK_SIZE` may set, below which a
/// thread at [`MAX_DEPTH`] would overflow before the budget stops it.
pub const MIN_STACK_MIB: usize = 64;

/// The largest stack, in MiB, `VLIE_STACK_SIZE` may set, past which the
/// size in bytes could overflow and the operating system refuses to create
/// the thread.
pub const MAX_STACK_MIB: usize = 4096;

/// Resolved stack size and any warning from an out-of-range `VLIE_STACK_SIZE`.
struct StackConfig {
    bytes: usize,
    warning: Option<String>,
}

fn parse_stack_config(value: Option<&str>) -> StackConfig {
    match stack_mib(value) {
        Some(mib) => StackConfig {
            bytes: mib * 1024 * 1024,
            warning: None,
        },
        None => {
            let raw = value.unwrap_or_default();
            tracing::warn!(
                value = %raw,
                min_mib = MIN_STACK_MIB,
                max_mib = MAX_STACK_MIB,
                default_mib = DEFAULT_STACK_MIB,
                "ignoring invalid VLIE_STACK_SIZE"
            );
            StackConfig {
                bytes: DEFAULT_STACK_MIB * 1024 * 1024,
                warning: Some(format!(
                    "Ignoring VLIE_STACK_SIZE={raw}, which isn't a whole number of MiB from \
                     {MIN_STACK_MIB} to {MAX_STACK_MIB}; using {DEFAULT_STACK_MIB}"
                )),
            }
        }
    }
}

fn stack_config() -> &'static StackConfig {
    static CONFIG: std::sync::OnceLock<StackConfig> = std::sync::OnceLock::new();
    CONFIG.get_or_init(|| {
        let value = std::env::var("VLIE_STACK_SIZE").ok();
        parse_stack_config(value.as_deref())
    })
}

/// The stack, in bytes, of every thread that runs analysis: the command
/// line's worker, the analysis pool and the language server's threads.
/// `VLIE_STACK_SIZE` sets it in MiB, for a machine whose address space or a
/// file whose nesting needs another size; a value that isn't a whole number
/// from [`MIN_STACK_MIB`] to [`MAX_STACK_MIB`] is ignored and falls back to
/// [`DEFAULT_STACK_MIB`], logging through `tracing` and recording the message
/// in [`stack_size_warning`] for CLI entry points to print before a
/// subscriber is installed.
pub fn stack_size() -> usize {
    stack_config().bytes
}

/// Warning recorded when `VLIE_STACK_SIZE` held an invalid or out-of-range
/// value and fell back to [`DEFAULT_STACK_MIB`].
pub fn stack_size_warning() -> Option<&'static str> {
    stack_config().warning.as_deref()
}

/// The stack in MiB that the value of `VLIE_STACK_SIZE` sets, or `None` for
/// a value it ignores. A returned size always fits in `usize` as bytes.
fn stack_mib(value: Option<&str>) -> Option<usize> {
    let Some(value) = value else {
        return Some(DEFAULT_STACK_MIB);
    };
    value
        .trim()
        .parse::<usize>()
        .ok()
        .filter(|mib| (MIN_STACK_MIB..=MAX_STACK_MIB).contains(mib))
        // 4096 MiB in bytes is past `usize` on a 32-bit target.
        .filter(|mib| mib.checked_mul(1024 * 1024).is_some())
}

/// How deep the current thread is, for tests and tracing.
pub fn current() -> u32 {
    DEPTH.with(Cell::get)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `VLIE_STACK_SIZE` sets the stack in MiB, a missing value keeps the
    /// default, and a malformed, too small or too large one is ignored.
    #[test]
    fn the_stack_size_comes_from_its_variable() {
        assert_eq!(stack_mib(None), Some(DEFAULT_STACK_MIB));
        assert_eq!(stack_mib(Some("512")), Some(512));
        assert_eq!(stack_mib(Some(" 128 ")), Some(128));
        assert_eq!(stack_mib(Some("4096")), Some(MAX_STACK_MIB));
        assert_eq!(stack_mib(Some("8")), None);
        assert_eq!(stack_mib(Some("4097")), None);
        assert_eq!(stack_mib(Some(&usize::MAX.to_string())), None);
        assert_eq!(stack_mib(Some("big")), None);
    }

    #[test]
    fn invalid_stack_size_records_warning_and_uses_default() {
        let valid = parse_stack_config(Some("128"));
        assert_eq!(valid.bytes, 128 * 1024 * 1024);
        assert_eq!(valid.warning, None);

        let invalid = parse_stack_config(Some("8"));
        assert_eq!(invalid.bytes, DEFAULT_STACK_MIB * 1024 * 1024);
        let warning = invalid.warning.expect("out-of-range value must warn");
        assert!(warning.contains("VLIE_STACK_SIZE=8"), "{warning}");
    }

    /// A guard counts its level until it drops (REQ-9889).
    #[test]
    fn guard_counts_until_dropped() {
        let before = current();
        let guard = enter().unwrap();
        assert_eq!(current(), before + 1);
        drop(guard);
        assert_eq!(current(), before);
    }

    /// The budget refuses a level past the limit, and gives levels back as
    /// guards drop (REQ-9889).
    #[test]
    fn enter_refuses_past_the_limit() {
        let mut guards = Vec::new();
        while let Some(guard) = enter() {
            guards.push(guard);
        }
        assert_eq!(current(), MAX_DEPTH);
        assert!(enter().is_none());
        guards.pop();
        assert!(enter().is_some());
    }

    /// An unwind through a walk gives its levels back, so a caught panic
    /// doesn't shrink the budget for the rest of the thread (REQ-9889).
    #[test]
    fn unwind_gives_levels_back() {
        let before = current();
        let result = std::panic::catch_unwind(|| {
            let _guard = enter().unwrap();
            panic!("inside a walk");
        });
        assert!(result.is_err());
        assert_eq!(current(), before);
    }
}
