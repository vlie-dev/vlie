// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! One recursion budget per thread for bounded parser nesting.
//!
//! Parser drivers in `vlie-parse-queries` run on explicit heap-backed task stacks and
//! hold one [`DepthGuard`] per nesting level. Holding the budget on heap frames
//! keeps native stack usage bounded on a default-size 2 MiB thread (REQ-9889)
//! while keeping parser diagnostics deterministic and bounding `rowan`
//! green-tree drop depth. HIR lowering, CFG construction, inference, and
//! downstream analyses run iteratively without imposing a per-pass recursion
//! cap.
//!
//! A parser driver calls [`enter`] once per level. While the returned guard
//! lives, the level counts; dropping it, by return or by unwinding, gives it
//! back. When [`enter`] returns `None` the driver stops descending, produces
//! its error node, and reports an internal-limit diagnostic.
//!
//! Declarations aren't driver tasks: a class body, a default value or an
//! annotation argument calls back into a driver, which can reach a declaration
//! again. Each such round trip costs native stack, so it also takes a level of
//! the much smaller native budget through [`enter_native`].

use std::cell::Cell;
use std::ffi::OsStr;

/// The deepest parser nesting a thread may reach.
///
/// Parser drivers hold each nesting level on an explicit heap-backed task
/// stack, so native call-stack usage stays bounded regardless of depth. The
/// cap keeps parser diagnostics deterministic and bounds `rowan` green-tree
/// drop depth while leaving headroom well above the deepest real code in the
/// corpus.
pub const MAX_DEPTH: u32 = 2_000;

/// The deepest a parser may call itself on the native stack of one thread.
///
/// A level costs at most about 3.5 KiB of a debug build's stack, so the limit
/// leaves half of a default 2 MiB thread to the caller. A nested declaration
/// takes one level, and its body, initializer or argument list another.
pub const MAX_NATIVE_DEPTH: u32 = 256;

thread_local! {
    static DEPTH: Cell<u32> = const { Cell::new(0) };
    static NATIVE_DEPTH: Cell<u32> = const { Cell::new(0) };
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

/// One level of native parser recursion, held for as long as the call lasts.
#[must_use = "the level is given back when the guard drops"]
#[derive(Debug)]
pub struct NativeDepthGuard {
    _private: (),
}

impl Drop for NativeDepthGuard {
    fn drop(&mut self) {
        NATIVE_DEPTH.with(|depth| depth.set(depth.get().saturating_sub(1)));
    }
}

/// Take one level of the thread's native recursion budget, or `None` when the
/// thread is already [`MAX_NATIVE_DEPTH`] calls deep.
pub fn enter_native() -> Option<NativeDepthGuard> {
    NATIVE_DEPTH.with(|depth| {
        let current = depth.get();
        if current >= MAX_NATIVE_DEPTH {
            return None;
        }
        depth.set(current + 1);
        Some(NativeDepthGuard { _private: () })
    })
}

/// The stack, in MiB, of every thread that runs analysis when
/// `VLIE_STACK_SIZE` doesn't set one. Provides generous headroom for deeply
/// nested Salsa query stacks; the reservation is virtual and committed as the
/// stack grows, on Linux and macOS alike, so it costs address space, not
/// memory.
pub const DEFAULT_STACK_MIB: usize = 256;

/// The smallest stack, in MiB, `VLIE_STACK_SIZE` may set as the lower bound
/// for configuring worker thread stack headroom.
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

fn parse_stack_config(value: Option<&OsStr>) -> StackConfig {
    let value = value.map(OsStr::to_string_lossy);
    let value = value.as_deref();
    match stack_mib(value) {
        Some(mib) => StackConfig {
            bytes: mib * 1024 * 1024,
            warning: None,
        },
        None => {
            let raw = value.unwrap_or_default();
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
    CONFIG.get_or_init(|| parse_stack_config(std::env::var_os("VLIE_STACK_SIZE").as_deref()))
}

/// The stack, in bytes, of every thread that runs analysis: the command
/// line's worker, the analysis pool and the language server's threads.
/// `VLIE_STACK_SIZE` sets it in MiB, for a machine whose address space or a
/// file whose nesting needs another size; a value that isn't a whole number
/// from [`MIN_STACK_MIB`] to [`MAX_STACK_MIB`] is ignored and falls back to
/// [`DEFAULT_STACK_MIB`], recording the message in [`stack_size_warning`] for the engine
/// to report after installing its subscriber.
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
        let valid = parse_stack_config(Some(OsStr::new("128")));
        assert_eq!(valid.bytes, 128 * 1024 * 1024);
        assert_eq!(valid.warning, None);

        let invalid = parse_stack_config(Some(OsStr::new("8")));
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

    /// The native budget refuses a level past its own limit, gives levels
    /// back as guards drop, and leaves the other budget alone (REQ-9889).
    #[test]
    fn enter_native_refuses_past_its_limit() {
        let walk_depth = current();
        let mut guards = Vec::new();
        while let Some(guard) = enter_native() {
            guards.push(guard);
        }
        assert_eq!(guards.len(), MAX_NATIVE_DEPTH as usize);
        assert_eq!(current(), walk_depth);
        guards.pop();
        let last = enter_native();
        assert!(last.is_some());
        assert!(enter_native().is_none());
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

    /// A value that isn't UTF-8 is as wrong as any other word, so it warns
    /// too. The variable is read once, so another process sets it.
    #[cfg(unix)]
    #[test]
    fn a_stack_size_that_is_not_unicode_warns() {
        use std::os::unix::ffi::OsStrExt;
        const CHILD: &str = "VLIE_TEST_STACK_NOT_UNICODE";
        if std::env::var_os(CHILD).is_some() {
            assert_eq!(stack_size(), DEFAULT_STACK_MIB * 1024 * 1024);
            let warning = stack_size_warning().expect("a malformed value must warn");
            assert!(warning.contains("VLIE_STACK_SIZE=12"), "{warning}");
            return;
        }
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "depth::tests::a_stack_size_that_is_not_unicode_warns",
            ])
            .env(CHILD, "1")
            .env("VLIE_STACK_SIZE", std::ffi::OsStr::from_bytes(b"12\xff"))
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
    }
}
