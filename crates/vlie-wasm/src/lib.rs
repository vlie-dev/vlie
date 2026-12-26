// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Runs admitted WebAssembly components in isolated, deterministic stores.
//!
//! # Testing
//!
//! | Invariant | Category (REQ-9420) | Requirement | Test |
//! | :-- | :-- | :-- | :-- |
//! | Engine settings are deterministic. | a pure data structure or algorithm | REQ-1428 | `tests::engine_settings_are_deterministic` |
//! | Data initialization consumes portable fuel. | a pure data structure or algorithm | REQ-1428 | `tests::data_initialization_has_a_portable_exact_fuel_count` |
//! | Each call has fresh state and repeatable fuel. | a pure data structure or algorithm | REQ-1428 | `tests::every_call_starts_with_fresh_state_and_repeatable_fuel` |
//! | Failed calls leave other packs available. | an error path that no source file can reach | REQ-1429 | `tests::exhausted_calls_are_repeatable_and_other_packs_continue` |
//! | Only reviewed WIT imports link. | bytecode decoding | REQ-1430 | `tests::capability_imports_and_runtime_loading_are_refused_at_admission` |
//! | Tampered and oversized components are refused. | bytecode decoding | REQ-8813, REQ-8816 | `tests::tampered_and_oversized_components_are_refused_before_compilation` |
//! | Shared memory is refused. | bytecode decoding | REQ-8813 | `tests::shared_memory_is_refused` |
//! | Memory is charged across core instances. | an error path that no source file can reach | REQ-8813 | `tests::memory_is_charged_across_all_core_instances` |
//! | Excessively nested binary code is refused. | bytecode decoding | REQ-8813 | `tests::excessively_nested_binary_code_is_refused_before_compilation` |
//! | Expanded instantiations are bounded before compilation. | bytecode decoding | REQ-8813 | `tests::expanded_instantiations_are_bounded_before_compilation` |
//! | Repeated component input is bounded before compilation. | bytecode decoding | REQ-8813 | `tests::repeated_component_input_is_bounded_before_compilation` |
//! | Internal component values resolve through aliases and arguments. | bytecode decoding | REQ-8813 | `tests::admitted_component_values_travel_through_arguments_and_aliases` |
//! | Core instance count is bounded. | an error path that no source file can reach | REQ-8813 | `tests::core_instance_count_is_bounded` |
//! | Memory count is bounded. | an error path that no source file can reach | REQ-8813 | `tests::memory_count_is_bounded` |
//! | Table count is bounded. | an error path that no source file can reach | REQ-8813 | `tests::table_count_is_bounded` |
//! | Recursive calls and table allocations are bounded. | an error path that no source file can reach | REQ-8813 | `tests::recursive_calls_and_table_allocations_are_bounded` |
//! | Host import lifting is bounded. | an error path that no source file can reach | REQ-8813 | `tests::host_import_lifting_is_bounded` |
//! | Total host import input is bounded. | an error path that no source file can reach | REQ-8813 | `tests::total_host_import_input_is_bounded` |
//! | A cancellation unwind stops guest execution. | concurrency or cancellation | REQ-8814 | `tests::cancellation_from_an_import_unwinds_after_guest_execution` |
//! | A cancelled probe stops guest execution. | concurrency or cancellation | REQ-8814 | `tests::cancellation_probe_returning_true_stops_the_guest` |
//! | Every semantic import polls cancellation and returns none when unavailable. | concurrency or cancellation | REQ-8815 | `imports::tests::every_semantic_import_polls_cancellation_and_returns_none` |

mod admission;
mod imports;
mod limits;

use std::panic::resume_unwind;

use semver::Version;
use sha2::{Digest, Sha256};
use vlie_ext_abi::{
    CallError, ClassDecl, ExtensionHost, ExtensionInfo, PluginFailure, PluginOutput,
};
use wasmtime::component::{Component, Instance, InstancePre};
use wasmtime::{Config, Engine, Store, Trap, WasmFeatures};

use crate::imports::{CallState, linker, with_cancellation};
use crate::limits::{COMPONENT_HANDLES, FUEL, HOSTCALL_BYTES, SOURCE_BYTES, STACK_BYTES};

/// The reason a component could not be admitted. Admission never runs guest code.
#[derive(Debug, thiserror::Error)]
pub enum LoadError {
    /// A duplicate pack identity would shadow an installed extension.
    #[error("pack {0} is already loaded")]
    Duplicate(String),
    /// The artifact does not match the caller's pinned digest.
    #[error("pack {0} has a different SHA-256 digest")]
    Digest(String),
    /// The component is larger than the source budget.
    #[error("pack {0} exceeds the {SOURCE_BYTES}-byte component limit")]
    Size(String),
    /// The component failed validation, compilation, or import checking.
    #[error("pack {pack}: {reason}")]
    Component {
        /// The identity of the refused pack.
        pack: String,
        /// The validation or linking failure, including the refused import.
        reason: String,
    },
    /// The declared interface version is incompatible.
    #[error("pack {0} uses an incompatible extension interface version {1}")]
    Version(String, Version),
}

/// A binary component and its verified identity, supplied by the workspace.
pub struct PackSource<'a> {
    /// Descriptor whose content hash is the pinned SHA-256 of the component.
    pub info: ExtensionInfo,
    /// Version of the WIT world the component was built for.
    pub version: Version,
    /// Binary component bytes. No precompiled code is accepted.
    pub bytes: &'a [u8],
}

/// An immutable collection of admitted components. An empty host needs no engine.
#[derive(Default)]
pub struct WasmHost {
    engine: Option<Engine>,
    components: Vec<InstancePre<CallState>>,
    info: Vec<ExtensionInfo>,
}

impl WasmHost {
    /// Validate and compile one pack before publishing its descriptor.
    ///
    /// # Errors
    ///
    /// Returns [`LoadError`] for an invalid binary, digest, version, identity,
    /// or import. The existing admitted packs remain available.
    pub fn load(&mut self, source: PackSource<'_>) -> Result<(), LoadError> {
        let PackSource {
            info,
            version,
            bytes,
        } = source;
        let failure = |reason: String| LoadError::Component {
            pack: info.id.to_string(),
            reason,
        };
        if self.info.iter().any(|loaded| loaded.id == info.id) {
            return Err(LoadError::Duplicate(info.id.to_string()));
        }
        if bytes.len() > SOURCE_BYTES {
            return Err(LoadError::Size(info.id.to_string()));
        }
        if <[u8; 32]>::from(Sha256::digest(bytes)) != info.content_hash {
            return Err(LoadError::Digest(info.id.to_string()));
        }
        if !vlie_ext_abi::compatible(&version) {
            return Err(LoadError::Version(info.id.to_string(), version));
        }
        admission::check(bytes).map_err(|error| failure(error.to_string()))?;
        let engine = match &self.engine {
            Some(engine) => engine,
            None => self
                .engine
                .insert(engine().map_err(|error| failure(format!("{error:#}")))?),
        };
        let component =
            Component::from_binary(engine, bytes).map_err(|error| failure(format!("{error:#}")))?;
        for (name, _) in component.component_type().imports(engine) {
            if !imports::allowed_interface(name) {
                return Err(failure(format!("refused import `{name}`")));
            }
        }
        let component = linker(engine)
            .and_then(|linker| linker.instantiate_pre(&component))
            .map_err(|error| failure(format!("refused import: {error:#}")))?;
        self.components.push(component);
        self.info.push(info);
        Ok(())
    }

    fn run<T>(
        &self,
        id: &str,
        rule: &str,
        cancelled: &dyn Fn() -> bool,
        execute: impl FnOnce(&mut Store<CallState>, Instance) -> wasmtime::Result<T>,
    ) -> Run<T> {
        let Some(component) = self
            .info
            .iter()
            .position(|info| info.id == id)
            .map(|index| &self.components[index])
        else {
            return Run {
                result: Err(PluginFailure::NotLoaded(id.into()).into()),
                fuel: 0,
            };
        };
        if cancelled() {
            return Run {
                result: Err(CallError::Cancelled),
                fuel: 0,
            };
        }
        let engine = component.engine();
        let mut store = Store::new(engine, CallState::default());
        store.limiter(|state| &mut state.limits);
        store.set_hostcall_fuel(HOSTCALL_BYTES);
        store.set_max_component_handles(COMPONENT_HANDLES);
        let result = with_cancellation(cancelled, || {
            store.set_fuel(FUEL).and_then(|()| {
                let instance = component.instantiate(&mut store)?;
                execute(&mut store, instance)
            })
        });
        let fuel = FUEL.saturating_sub(store.get_fuel().unwrap_or(FUEL));
        let state = store.into_data();
        if let Some(payload) = state.panic {
            resume_unwind(payload);
        }
        let result = if state.cancelled || cancelled() {
            Err(CallError::Cancelled)
        } else {
            result.map_err(|error| {
                let reason = if let Some(limit) = state.limits.exceeded {
                    limit.to_string()
                } else if let Some(trap) = error.downcast_ref::<Trap>() {
                    match trap {
                        Trap::OutOfFuel => format!("fuel exhausted after {FUEL} units"),
                        Trap::HostcallFuelExhausted => {
                            format!("hostcall fuel exhausted at {HOSTCALL_BYTES} bytes")
                        }
                        other => other.to_string(),
                    }
                } else {
                    let cause = error.root_cause().to_string();
                    if cause.starts_with("resource limit exceeded: ") {
                        cause
                    } else {
                        tracing::warn!(pack = id, rule, error = %format_args!("{error:#}"), "component execution failed");
                        "component execution failed".to_owned()
                    }
                };
                PluginFailure::Error(format!("pack {id}, rule {rule}: {reason}")).into()
            })
        };
        Run { result, fuel }
    }
}

struct Run<T> {
    result: Result<T, CallError>,
    fuel: u64,
}

impl ExtensionHost for WasmHost {
    fn extensions(&self) -> &[ExtensionInfo] {
        &self.info
    }

    fn evaluate(
        &self,
        id: &str,
        _class: &ClassDecl,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<PluginOutput, CallError> {
        // The pack world is import-only. Its start functions constitute execution
        // at the declaration boundary until a typed export is part of the world.
        let Run { result, fuel } =
            self.run(id, "members", cancelled, |_, _| Ok(PluginOutput::default()));
        tracing::trace!(
            pack = id,
            rule = "members",
            fuel,
            "WebAssembly extension call"
        );
        result
    }
}

fn engine() -> wasmtime::Result<Engine> {
    let mut config = Config::new();
    config
        .consume_fuel(true)
        .memory_init_cow(false)
        .epoch_interruption(false)
        .cranelift_nan_canonicalization(true)
        .relaxed_simd_deterministic(true)
        .wasm_features(WasmFeatures::THREADS, false)
        .shared_memory(false)
        .wasm_memory64(false)
        .wasm_features(
            WasmFeatures::CM_ASYNC | WasmFeatures::SHARED_EVERYTHING_THREADS,
            false,
        )
        .concurrency_support(false)
        .max_wasm_stack(STACK_BYTES)
        .wasm_backtrace_max_frames(None);
    Engine::new(&config)
}

#[cfg(test)]
mod tests;
