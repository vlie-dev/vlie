// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::any::Any;
use std::panic::{AssertUnwindSafe, catch_unwind};

use semver::Version;
use wasmtime::Engine;
use wasmtime::component::{HasSelf, Linker};

use crate::limits::{Exceeded, HOSTCALL_BYTES, Limits, TOTAL_HOSTCALL_BYTES};

mod bindings {
    wasmtime::component::bindgen!({
        path: "../../../wit",
        world: "pack",
        imports: { default: trappable },
    });
}

pub use bindings::vlie::ext::{semantic, types};

// Wasmtime requires a static store type. A synchronous invocation borrows
// the Salsa cancellation probe on its own thread for precisely the call.
scoped_tls_hkt::scoped_thread_local!(static CANCELLATION: for<'a> &'a (dyn Fn() -> bool + 'a));

pub fn with_cancellation<T>(probe: &dyn Fn() -> bool, run: impl FnOnce() -> T) -> T {
    CANCELLATION.set(probe, run)
}

pub struct CallState {
    pub(super) limits: Limits,
    pub(super) cancelled: bool,
    pub(super) panic: Option<Box<dyn Any + Send>>,
    remaining_input: usize,
}

impl Default for CallState {
    fn default() -> Self {
        Self {
            limits: Limits::default(),
            cancelled: false,
            panic: None,
            remaining_input: TOTAL_HOSTCALL_BYTES,
        }
    }
}

impl CallState {
    /// Whether a semantic host call observed cancellation.
    pub fn was_cancelled(&self) -> bool {
        self.cancelled
    }

    fn unavailable<T>(&mut self, input_bytes: usize) -> wasmtime::Result<Option<T>> {
        // A probe can call Salsa. After an unwind, only its payload is read;
        // Wasmtime exits the call and the runtime discards the entire store.
        let probe = catch_unwind(AssertUnwindSafe(|| CANCELLATION.with(|probe| probe())));
        match probe {
            Ok(false) => {
                let Some(remaining) = self.remaining_input.checked_sub(input_bytes) else {
                    self.limits.exceeded = Some(Exceeded::HostInput);
                    return Err(wasmtime::Error::msg("host import input budget exhausted"));
                };
                self.remaining_input = remaining;
                Ok(None)
            }
            Ok(true) => {
                self.cancelled = true;
                Err(wasmtime::Error::msg("extension call cancelled"))
            }
            Err(payload) => {
                self.panic = Some(payload);
                Err(wasmtime::Error::msg("extension host import unwound"))
            }
        }
    }
}

pub(super) fn allowed_interface(name: &str) -> bool {
    let Some((interface, version)) = name.split_once('@') else {
        return false;
    };
    matches!(interface, "vlie:ext/types" | "vlie:ext/semantic")
        && Version::parse(version).is_ok_and(|version| vlie_extension_abi::compatible(&version))
}

impl types::Host for CallState {}

impl semantic::Host for CallState {
    fn resolve(&mut self, _reference: u32) -> wasmtime::Result<Option<String>> {
        self.unavailable(0)
    }

    fn resolve_path(&mut self, path: String) -> wasmtime::Result<Option<String>> {
        // UTF-16 may use twice the decoded UTF-8 length. Charge the upper bound.
        self.unavailable(path.len().saturating_mul(2))
    }

    fn type_of(&mut self, _expression: u32) -> wasmtime::Result<Option<semantic::TypeAnswer>> {
        self.unavailable(0)
    }

    fn annotations(
        &mut self,
        _declaration: u32,
    ) -> wasmtime::Result<Option<semantic::AnnotationsAnswer>> {
        self.unavailable(0)
    }

    fn supertypes(
        &mut self,
        arena: types::Arena,
        _root: u32,
    ) -> wasmtime::Result<Option<semantic::TypesAnswer>> {
        // Wasmtime already bounds a single arena lift. Reserve that full amount
        // for each nonempty arena rather than traversing a second owned graph.
        let bytes = if arena.types.is_empty() && arena.values.is_empty() && arena.members.is_empty()
        {
            0
        } else {
            HOSTCALL_BYTES
        };
        self.unavailable(bytes)
    }

    fn dependencies(&mut self) -> wasmtime::Result<Option<Vec<types::Dependency>>> {
        self.unavailable(0)
    }
}

pub(super) fn linker(engine: &Engine) -> wasmtime::Result<Linker<CallState>> {
    let mut linker = Linker::new(engine);
    bindings::Pack::add_to_linker::<_, HasSelf<_>>(&mut linker, |state| state)?;
    Ok(linker)
}

