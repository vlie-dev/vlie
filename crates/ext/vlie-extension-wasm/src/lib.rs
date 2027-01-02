// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Deterministic Wasmtime component host with reviewed WIT imports and
//! cancellation trampoline (SPC-0333).
//!
//! # Testing
//!
//! | Invariant | Category (REQ-9420) | Requirement | Test |
//! | :-- | :-- | :-- | :-- |
//! | Engine settings are deterministic. | a pure data structure or algorithm | REQ-1428 | `tests/crates/vlie-extension-wasm-tests/tests/wasm_contracts/host.rs::engine_settings_are_deterministic` |
//! | Data initialization consumes portable fuel. | a pure data structure or algorithm | REQ-1428 | `tests/crates/vlie-extension-wasm-tests/tests/public_contract.rs::data_initialization_has_a_portable_exact_fuel_count` |
//! | Each call has fresh state and repeatable fuel. | a pure data structure or algorithm | REQ-1428 | `tests/crates/vlie-extension-wasm-tests/tests/wasm_contracts/host.rs::every_call_starts_with_fresh_state_and_repeatable_fuel` |
//! | Failed calls leave other packs available. | an error path that no source file can reach | REQ-1429 | `tests/crates/vlie-extension-wasm-tests/tests/public_contract.rs::exhausted_calls_are_repeatable_and_other_packs_continue` |
//! | Only reviewed WIT imports link. | bytecode decoding | REQ-1430 | `tests/crates/vlie-extension-wasm-tests/tests/public_contract.rs::capability_imports_and_runtime_loading_are_refused_at_admission` |
//! | Tampered and oversized components are refused. | bytecode decoding | REQ-8813, REQ-8816 | `tests/crates/vlie-extension-wasm-tests/tests/public_contract.rs::tampered_and_oversized_components_are_refused_before_compilation` |
//! | Shared memory is refused. | bytecode decoding | REQ-8813 | `tests/crates/vlie-extension-wasm-tests/tests/public_contract.rs::shared_memory_is_refused` |
//! | Memory is charged across core instances. | an error path that no source file can reach | REQ-8813 | `tests/crates/vlie-extension-wasm-tests/tests/public_contract.rs::memory_is_charged_across_all_core_instances` |
//! | Excessively nested binary code is refused. | bytecode decoding | REQ-8813 | `tests/crates/vlie-extension-wasm-tests/tests/public_contract.rs::excessively_nested_binary_code_is_refused_before_compilation` |
//! | Expanded instantiations are bounded before compilation. | bytecode decoding | REQ-8813 | `tests/crates/vlie-extension-wasm-tests/tests/wasm_contracts/host.rs::expanded_instantiations_are_bounded_before_compilation` |
//! | Repeated component input is bounded before compilation. | bytecode decoding | REQ-8813 | `tests/crates/vlie-extension-wasm-tests/tests/wasm_contracts/host.rs::repeated_component_input_is_bounded_before_compilation` |
//! | Internal component values resolve through aliases and arguments. | bytecode decoding | REQ-8813 | `tests/crates/vlie-extension-wasm-tests/tests/public_contract.rs::admitted_component_values_travel_through_arguments_and_aliases` |
//! | Core instance count is bounded. | an error path that no source file can reach | REQ-8813 | `tests/crates/vlie-extension-wasm-tests/tests/public_contract.rs::core_instance_count_is_bounded` |
//! | Memory count is bounded. | an error path that no source file can reach | REQ-8813 | `tests/crates/vlie-extension-wasm-tests/tests/public_contract.rs::memory_count_is_bounded` |
//! | Table count is bounded. | an error path that no source file can reach | REQ-8813 | `tests/crates/vlie-extension-wasm-tests/tests/public_contract.rs::table_count_is_bounded` |
//! | Recursive calls and table allocations are bounded. | an error path that no source file can reach | REQ-8813 | `tests/crates/vlie-extension-wasm-tests/tests/public_contract.rs::recursive_calls_and_table_allocations_are_bounded` |
//! | Host import lifting is bounded. | an error path that no source file can reach | REQ-8813 | `tests/crates/vlie-extension-wasm-tests/tests/public_contract.rs::host_import_lifting_is_bounded` |
//! | Total host import input is bounded. | an error path that no source file can reach | REQ-8813 | `tests/crates/vlie-extension-wasm-tests/tests/public_contract.rs::total_host_import_input_is_bounded` |
//! | A cancellation unwind stops guest execution. | concurrency or cancellation | REQ-8814 | `tests/crates/vlie-extension-wasm-tests/tests/public_contract.rs::cancellation_from_an_import_unwinds_after_guest_execution` |
//! | A cancelled probe stops guest execution. | concurrency or cancellation | REQ-8814 | `tests/crates/vlie-extension-wasm-tests/tests/public_contract.rs::cancellation_probe_returning_true_stops_the_guest` |
//! | Every semantic import polls cancellation and returns none when unavailable. | concurrency or cancellation | REQ-8815 | `tests/crates/vlie-extension-wasm-tests/tests/wasm_contracts/semantic_imports.rs::every_semantic_import_polls_cancellation_and_returns_none` |
//! | A second load of the same pack deserializes from disk cache without compiling. | a pure data structure or algorithm | REQ-1428 | `tests/crates/vlie-extension-wasm-tests/tests/wasm_contracts/host.rs::cached_pack_deserializes_on_second_load_without_compiling` |
//! | Changing the engine config hash or wasmtime version misses the cache. | a pure data structure or algorithm | REQ-1428 | `tests/crates/vlie-extension-wasm-tests/tests/wasm_contracts/host.rs::changing_wasmtime_version_or_engine_config_hash_misses_cache` |
//! | Truncated and tampered cache files fall back to compiling and are replaced. | an error path that no source file can reach | REQ-8816 | `tests/crates/vlie-extension-wasm-tests/tests/wasm_contracts/host.rs::truncated_and_tampered_cache_files_fall_back_to_compiling_and_replace_entry` |
//! | Unreadable, mismatched, and deserialization-error cache files fall back and are replaced. | an error path that no source file can reach | REQ-8816 | `tests/crates/vlie-extension-wasm-tests/tests/wasm_contracts/host.rs::unreadable_mismatched_and_deserialization_error_cache_entries_fall_back` |
//! | Unsafe or unwritable cache directories fail closed to source compilation. | an error path that no source file can reach | REQ-8816 | `tests/crates/vlie-extension-wasm-tests/tests/wasm_contracts/host.rs::unsafe_and_unwritable_cache_directories_fail_closed` |
//! | Concurrent loads never observe partial cache files. | concurrency or cancellation | REQ-1428 | `tests/crates/vlie-extension-wasm-tests/tests/wasm_contracts/host.rs::concurrent_cache_loads_never_observe_partial_files` |
//! | Refused packs are never cached and symlinks at cache paths are ignored. | an error path that no source file can reach | REQ-8810, REQ-8816 | `tests/crates/vlie-extension-wasm-tests/tests/wasm_contracts/host.rs::refused_pack_is_never_cached_and_symlink_cache_entry_is_ignored` |
//! | A damaged component is admitted or refused without a panic. | an error path that no source file can reach | REQ-8810 | `tests/crates/vlie-extension-wasm-tests/tests/wasm_contracts/host.rs::a_damaged_component_is_admitted_or_refused` |
//! | Core modules, duplicate ids, incompatible versions, and pre-call cancellations are rejected cleanly. | an error path that no source file can reach | REQ-1432, REQ-8814 | `tests/crates/vlie-extension-wasm-tests/tests/wasm_contracts/host.rs::core_module_duplicate_version_and_cancel_precedence_hold` |
//! | Store handle-limit errors surface their cause cleanly. | an error path that no source file can reach | REQ-8813, REQ-8814 | `tests/crates/vlie-extension-wasm-tests/tests/wasm_contracts/execution_errors.rs::handle_limit_error_surfaces_reason` |
//! | Oversized compiled cache payloads are refused before writing to disk. | an error path that no source file can reach | REQ-8816 | `tests/crates/vlie-extension-wasm-tests/tests/wasm_contracts/cache.rs::write_atomic_refuses_payload_over_limit` |
//! | Unix FIFO cache entries open non-blocking and are refused as non-regular files. | an error path that no source file can reach | REQ-8810, REQ-8816 | `tests/crates/vlie-extension-wasm-tests/tests/wasm_contracts/cache.rs::fifo_cache_entry_does_not_block_and_is_ignored` |
//! | Opened Windows reparse-point cache attributes are refused after opening. | an error path that no source file can reach | REQ-8810, REQ-8816 | `tests/crates/vlie-extension-wasm-tests/tests/wasm_contracts/cache.rs::opened_windows_reparse_point_is_refused` |
//! | Malformed binary headers are refused separately from core modules. | bytecode decoding | REQ-8810 | `tests/crates/vlie-extension-wasm-tests/tests/wasm_contracts/admission.rs::component_admission_distinguishes_binary_errors_from_core_modules` |
//! | Container nesting counts the root, nested components and core modules. | bytecode decoding | REQ-8813 | `tests/crates/vlie-extension-wasm-tests/tests/wasm_contracts/admission.rs::component_admission_applies_container_depth_to_modules_and_components` |
//! | Expression depth is bounded per function across block, loop, if and try expressions. | bytecode decoding | REQ-8813 | `tests/crates/vlie-extension-wasm-tests/tests/wasm_contracts/admission.rs::component_admission_counts_structured_expression_depth_in_each_function` |
//! | Expansion counts the root, actual and synthetic instances at the limit. | bytecode decoding | REQ-8813 | `tests/crates/vlie-extension-wasm-tests/tests/wasm_contracts/admission.rs::component_admission_counts_root_and_synthetic_instances_at_exact_limit` |
//! | Repeated component bytes are charged only for instantiated definitions. | bytecode decoding | REQ-8813 | `tests/crates/vlie-extension-wasm-tests/tests/wasm_contracts/admission.rs::component_admission_counts_repeated_bytes_only_for_instantiated_definitions` |
//! | Unknown component indices or scopes cannot be instantiated. | bytecode decoding | REQ-8813 | `tests/crates/vlie-extension-wasm-tests/tests/wasm_contracts/admission.rs::component_admission_rejects_unresolvable_component_targets` |
//! | Instance arguments preserve exported component identity and expansion cost. | bytecode decoding | REQ-8813 | `tests/crates/vlie-extension-wasm-tests/tests/wasm_contracts/admission.rs::component_admission_tracks_exported_instances_passed_as_arguments` |
//! | Only compatible interface names of instance kind are admitted as root imports. | bytecode decoding | REQ-1430, REQ-1432 | `tests/crates/vlie-extension-wasm-tests/tests/wasm_contracts/admission.rs::component_admission_restricts_root_import_names_versions_and_kinds` |
//! | Guest memory maximum denial does not consume the shared host allowance. | an error path that no source file can reach | REQ-8813 | `tests/crates/vlie-extension-wasm-tests/tests/public_contract.rs::guest_memory_maximum_refusal_does_not_consume_host_allowance` |
//! | Guest table maximum denial does not consume the shared host allowance. | an error path that no source file can reach | REQ-8813 | `tests/crates/vlie-extension-wasm-tests/tests/public_contract.rs::guest_table_maximum_refusal_does_not_consume_host_allowance` |
//! | Table allocations across core instances consume one common budget. | an error path that no source file can reach | REQ-8813 | `tests/crates/vlie-extension-wasm-tests/tests/public_contract.rs::aggregate_table_elements_are_charged_at_exact_limit` |
//! | A final cancellation probe overrides a result or trap. | concurrency or cancellation | REQ-8814 | `tests/crates/vlie-extension-wasm-tests/tests/public_contract.rs::host_final_cancellation_precedes_guest_trap_and_discards_successful_output` |
//! | A refused pack does not disturb the descriptors and instances already loaded. | an error path that no source file can reach | REQ-1429 | `tests/crates/vlie-extension-wasm-tests/tests/public_contract.rs::load_refusals_preserve_descriptor_order_and_leave_no_partial_pack` |
//! | Path imports charge two input bytes for every decoded UTF-8 byte. | an error path that no source file can reach | REQ-8813 | `tests/crates/vlie-extension-wasm-tests/tests/wasm_contracts/semantic_imports.rs::semantic_import_path_budget_charges_utf16_upper_bound` |
//! | Nonempty type, value or member arenas each reserve a full hostcall allowance. | an error path that no source file can reach | REQ-8813 | `tests/crates/vlie-extension-wasm-tests/tests/wasm_contracts/semantic_imports.rs::semantic_import_arena_budget_charges_for_each_nonempty_collection` |
//! | Cancellation takes precedence over exhausted import input allowance. | concurrency or cancellation | REQ-8813, REQ-8814 | `tests/crates/vlie-extension-wasm-tests/tests/wasm_contracts/semantic_imports.rs::semantic_import_cancellation_precedes_exhausted_budget` |
//! | Cache keys bind every byte of the content, version and configuration. | property over generated input | REQ-8816 | `tests/crates/vlie-extension-wasm-tests/tests/wasm_contracts/cache.rs::cache_digest_binds_content_version_and_configuration_in_order` |
//! | The encoded cache envelope carries the exact key, digest and payload length. | property over generated input | REQ-8816 | `tests/crates/vlie-extension-wasm-tests/tests/wasm_contracts/cache.rs::cache_write_round_trips_exact_envelope_and_replaces_entry` |
//! | A cache publication failure retains the old directory and cleans up the temporary file. | an error path that no source file can reach | REQ-8816 | `tests/crates/vlie-extension-wasm-tests/tests/wasm_contracts/cache.rs::cache_atomic_failure_does_not_replace_a_directory_or_leak_temporary_file` |
//! | Cache reads refuse missing, nonregular and oversized entries. | an error path that no source file can reach | REQ-8816 | `tests/crates/vlie-extension-wasm-tests/tests/wasm_contracts/cache.rs::cache_reader_refuses_nonregular_missing_and_oversized_entries` |
//! | Cache reads and writes refuse a symlinked root. | an error path that no source file can reach | REQ-8816 | `tests/crates/vlie-extension-wasm-tests/tests/wasm_contracts/cache.rs::cache_reader_and_writer_refuse_a_symlinked_cache_root` |
//! | Source binary admission accepts exactly its byte allowance and refuses one more byte. | bytecode decoding | REQ-8813 | `tests/crates/vlie-extension-wasm-tests/tests/public_contract.rs::component_admission_accepts_the_exact_source_byte_limit` |
//! | Each validation failure reports its pack identity and leaves loaded packs available. | an error path that no source file can reach | REQ-1429, REQ-8816 | `tests/crates/vlie-extension-wasm-tests/tests/public_contract.rs::load_refusals_preserve_the_identity_in_each_validation_error` |
//! | Invalid resource growth propagates limiter failures and discards the store. | an error path that no source file can reach | REQ-8813 | `tests/crates/vlie-extension-wasm-tests/tests/wasm_contracts/execution_errors.rs::invalid_native_resource_growth_aborts_the_invocation_without_continuing` |
//!
//! Binary admission and generated imports run over owned in-memory inputs.
//! Cache filesystem tests exercise the real adapter because no substitute
//! can verify permission bits, no-follow opens, or atomic publication. Native
//! allocation failures, engine-construction failures with the fixed valid
//! configuration, and a concurrent replacement between metadata and open
//! remain platform conditions. Tests exercise the corresponding refusal
//! contracts without depending on an allocator failure or a race occurring
//! at a particular instruction.

pub mod admission;
pub mod cache;
pub mod imports;
mod limits;

use std::panic::resume_unwind;
use std::path::PathBuf;

use semver::Version;
use sha2::{Digest, Sha256};
use vlie_extension_abi::{
    CallError, ClassDecl, ExtensionHost, ExtensionInfo, PluginFailure, PluginOutput,
};
use wasmtime::component::{Component, Instance, InstancePre, Linker};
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
#[derive(Debug)]
pub struct PackSource<'a> {
    /// Descriptor whose content hash is the pinned SHA-256 of the component.
    pub info: ExtensionInfo,
    /// Version of the WIT world the component was built for.
    pub version: Version,
    /// Binary component bytes. No precompiled code is accepted.
    pub bytes: &'a [u8],
}

/// Lazily constructed engine, reviewed WIT linker, and cached config digest.
struct CompiledEngine {
    engine: Engine,
    linker: Linker<CallState>,
    config_hash: [u8; 32],
}

impl CompiledEngine {
    fn from_engine(engine: Engine) -> wasmtime::Result<Self> {
        let linker = linker(&engine)?;
        let config_hash = cache::engine_config_hash(&engine);
        Ok(Self {
            engine,
            linker,
            config_hash,
        })
    }
}

/// An immutable collection of admitted components. An empty host needs no engine.
#[derive(Default)]
pub struct WasmHost {
    compiled: Option<CompiledEngine>,
    cache: Option<cache::DiskCache>,
    components: Vec<InstancePre<CallState>>,
    info: Vec<ExtensionInfo>,
}

impl WasmHost {
    /// Create an empty host that caches compiled components under `cache_dir`.
    ///
    /// Cache entries are keyed by the pack's SHA-256 content hash, the
    /// `wasmtime` version, and a hash of the engine configuration. Missing,
    /// unreadable, truncated, or mismatched entries fall back to compiling and
    /// are atomically replaced.
    pub fn with_cache_dir(cache_dir: PathBuf) -> Self {
        Self {
            cache: Some(cache::DiskCache::new(cache_dir)),
            ..Self::default()
        }
    }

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
        if !vlie_extension_abi::compatible(&version) {
            return Err(LoadError::Version(info.id.to_string(), version));
        }
        admission::check(bytes).map_err(|error| failure(error.to_string()))?;
        let compiled = match &self.compiled {
            Some(compiled) => compiled,
            None => {
                let created = engine()
                    .and_then(CompiledEngine::from_engine)
                    .map_err(|error| failure(format!("{error:#}")))?;
                tracing::debug!(engine_initialized = true, "initialized WebAssembly extension engine");
                self.compiled.insert(created)
            }
        };
        let (component, cache_hit) = if let Some(component) =
            self.cache.as_ref().and_then(|cache| {
                cache.load(&compiled.engine, &compiled.config_hash, &info.content_hash)
            }) {
            tracing::debug!(pack = %info.id, cache_hit = true, "loaded compiled WebAssembly extension from cache");
            (component, true)
        } else {
            let component = Component::from_binary(&compiled.engine, bytes)
                .map_err(|error| failure(format!("{error:#}")))?;
            tracing::debug!(pack = %info.id, cache_hit = false, "compiled WebAssembly extension from source");
            (component, false)
        };
        for (name, _) in component.component_type().imports(&compiled.engine) {
            if !imports::allowed_interface(name) {
                return Err(failure(format!("refused import `{name}`")));
            }
        }
        let pre = compiled
            .linker
            .instantiate_pre(&component)
            .map_err(|error| failure(format!("refused import: {error:#}")))?;
        if !cache_hit && let Some(cache) = &self.cache {
            cache.store(&compiled.config_hash, &info.content_hash, &component);
        }
        self.components.push(pre);
        self.info.push(info);
        Ok(())
    }

    /// Instantiate an admitted component in a fresh bounded store and run one
    /// invocation against the resulting instance.
    pub fn run<T>(
        &self,
        id: &str,
        rule: &str,
        cancelled: &dyn Fn() -> bool,
        execute: impl FnOnce(&mut Store<CallState>, Instance) -> wasmtime::Result<T>,
    ) -> Run<T> {
        if cancelled() {
            return Run {
                result: Err(CallError::Cancelled),
                fuel: 0,
            };
        }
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
                let reason = execution_error_reason(state.limits.exceeded, &error, id, rule);
                PluginFailure::Error(format!("pack {id}, rule {rule}: {reason}")).into()
            })
        };
        Run { result, fuel }
    }
}

fn execution_error_reason(
    exceeded: Option<limits::Exceeded>,
    error: &wasmtime::Error,
    id: &str,
    rule: &str,
) -> String {
    if let Some(limit) = exceeded {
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
        if cause.starts_with("resource limit exceeded: ")
            || cause.contains("store handle limit exceeded")
        {
            cause
        } else {
            tracing::warn!(pack = id, rule, error = %format_args!("{error:#}"), "component execution failed");
            "component execution failed".to_owned()
        }
    }
}

/// Result and consumed fuel of one bounded extension invocation.
pub struct Run<T> {
    /// Invocation return value or cancellation or failure.
    pub result: Result<T, CallError>,
    /// Fuel units consumed by the invocation.
    pub fuel: u64,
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
