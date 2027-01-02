---
id: SPC-0333
artifact: spec
status: live
revised: 2026-12-31
states: [REQ-1428, REQ-1429, REQ-1430, REQ-1432]
---

# Extension interface

## Status

| Field                   | Value                                                                                                                  |
| ----------------------- | ---------------------------------------------------------------------------------------------------------------------- |
| Implementation state    | **Implemented** WIT contract, component admission, compiled-pack disk cache, restricted imports and per-call execution |
| Owning crates / modules | `wit/vlie-ext.wit`, `vlie-extension-abi`, `vlie-extension-wasm`, `vlie-workspace::ExtensionHosts`                      |

## Scope

This specification defines the WebAssembly binding of the extension
interface: the WIT package a pack is built against, how it mirrors the
`vlie-extension-abi` model, its version, which versions are accepted,
and the Wasmtime host that admits and executes components. The model and
the Starlark runtime that reads it are in `SPC-0330`, and what extension
code may reach is in `SPC-0332`.

## Boundary

`wit/vlie-ext.wit` and the public types of `vlie-extension-abi` are one
contract in two forms. A pack sees the WIT form, and Vlie's crates see
the Rust form; no semantic crate sees generated bindings. The host
contract (`ExtensionHost`, its descriptors and failures) and the version
types are not part of the binding.

## Behaviour

### Package

The binding is one WIT package, `vlie:ext@2.0.0`, whose version is
`API_VERSION`. It holds:

- `interface types`: the data model.
- `interface semantic`: the host functions a pack may call.
- `world pack`: imports the two interfaces and exports nothing.

### Data model

Names are the Rust names in kebab case, escaped with `%` where WIT
reserves them.

| Rust                            | WIT                                       |
| ------------------------------- | ----------------------------------------- |
| Struct with named fields        | `record`                                  |
| One-field tuple struct          | Type alias                                |
| Enum without payloads           | `enum`                                    |
| Any other enum                  | `variant`                                 |
| Variant case with named fields  | A case holding the record `<case>-<enum>` |
| `SmolStr`, `String`, `Arc<str>` | `string`                                  |
| `Vec`, `Option`, tuple          | `list`, `option`, `tuple`                 |
| `Box<T>`                        | `T`                                       |
| `Type`                          | `type-id`                                 |
| `AnnotationValue`               | `value-id`                                |
| `NestedClassOut.members`        | `list<member-id>`                         |

WIT has no recursive types, so the last three rows are indexes into an
`arena` of types, annotation values and members that travels with the
message holding them. An arena entry names only entries before it, so a
message holds no cycle.

### Host functions

Every function returns `none` when the host can't answer. A syntax node
is an opaque `node-id` that is valid during the call that received it,
and a resolved declaration is its qualified name.

| Function       | Takes                     | Answers                                     |
| -------------- | ------------------------- | ------------------------------------------- |
| `resolve`      | The node of a reference   | The qualified name of the declaration       |
| `resolve-path` | A dotted path             | The qualified name of the declaration       |
| `type-of`      | The node of an expression | Its type, with the arena                    |
| `annotations`  | The node of a declaration | Its annotations, with the arena             |
| `supertypes`   | An arena and a type in it | The direct supertypes, with their arena     |
| `dependencies` | Nothing                   | The group, artifact and version of each one |

`vlie-extension-wasm` generates its linker bindings from this WIT world.
During a declaration-stage call the host has no semantic view, so all
six functions return `none`. Each checks cancellation before returning.

### Versioning and compatibility

`API_VERSION` follows SemVer. A minor version adds a field, a kind, a
constructor or a host function; a major version may remove or rename
one. `vlie_extension_abi::compatible(pack)` accepts the version a pack
was built for when its major version equals `API_VERSION`'s, its minor
version is not newer, and it carries no pre-release identifier
(`REQ-1432`). The patch version doesn't count. A pre-release or newer
minor version is refused because the pack may use a part this interface
lacks, and an upgrade within a major version keeps every accepted pack
accepted.

A Starlark manifest states a SemVer range instead, which `SPC-0330`
defines. The ABI also owns the offered-minor version policy for the
separately versioned script API.

### Component admission and execution

`vlie-extension-wasm` accepts binary components of at most 1 MiB and
verifies the component bytes against their pinned SHA-256 digest before
compilation. The binary reader rejects core Wasm modules
(`Encoding::Module`) before engine creation or cache lookup and refuses
container nesting beyond 64 levels and structured expression nesting
beyond 256 levels. Before compiling, the binary reader follows component
values through definitions, arguments, exports, and lexical aliases with
a bounded worklist. It counts the root instance and every expanded
component and core instance declaration, including synthetic instances,
and refuses more than 128 instances or 8 MiB of expanded component
input. It refuses an instantiation whose target cannot be resolved from
the admitted binary. Wasmtime compiles each component with Cranelift and
checks its imports against the WIT-generated linker before any start
function runs. The linker admits only the two compatible `vlie:ext`
interfaces and the functions above. It links no WASI implementation.

One engine configuration enables fuel metering, NaN canonicalization and
deterministic relaxed SIMD. Threads, shared memory, asynchronous
component execution, epoch interruption, and copy-on-write memory
initialization are disabled. The latter makes active data initialization
consume fuel consistently across release platforms. Each call creates a
fresh store, instantiates the component and executes its entry point
within the same budget. The import-only world runs its start functions
and returns an empty declaration output on success. The store has
1,000,000 fuel units, 16 MiB of total linear memory, 16,384 total table
elements, at most 32 each of core instances, memories, and tables, 4,096
component handle slots, and a 256 KiB Wasm stack. Each host import has 1
MiB of separate Wasmtime lifting fuel to bound the data copied from
guest memory into host values. A call has a separate 16 MiB aggregate
input lifting allowance. Resolve-path charges twice the decoded string
length to account for UTF-16 encoding, and a nonempty arena reserves the
full per-import allowance. The last refused crossing can copy up to 1
MiB more, so total variable-size lifting is bounded by 17 MiB. Scalar
imports also consume instruction fuel. A memory or table request over
the host limit traps immediately. Guest backtraces are disabled. An
entry-point failure discards the entire store. The host logs engine
creation, source compilation and compiled-cache hits at debug level.

A synchronous host import checks the call's cancellation probe inside a
panic boundary. The probe is borrowed in scoped thread-local storage for
the duration of the call, because Wasmtime requires a static store type.
A panic is retained as owned data and returned to the guest as a trap.
After guest execution has stopped, the call drops the store and resumes
the original unwind. A probe that returns cancellation also ends the
call, allowing declaration analysis to re-raise the revision's
cancellation. No cancelled answer is memoized.

`ExtensionHosts` combines the Starlark and Wasmtime hosts in the
workspace database, rejects duplicate identities across runtimes and
publishes both sets of descriptors in application order. The workspace
manifest discovery accepts Starlark source extensions. The caller adds
pinned binary packs to `CollectedExtensions` with their descriptor,
version and bytes. `admit_pack` invokes `WasmHost::load` and records a
refusal in `RefusedExtension` on failure. `apply_collected_extensions`
installs the admitted hosts and returns the refusal report that the
workspace's callers display.

### Compiled-pack disk cache

`WasmHost::with_cache_dir` caches compiled WebAssembly components on
disk. Binary admission and the compiled-cache implementation are
internal to the host. `ExtensionHosts` uses
`vlie_core::configured_user_cache_dir()` joined with `wasm/`
(`$XDG_CACHE_HOME/vlie/wasm`, `%LOCALAPPDATA%\vlie\wasm` or
`%USERPROFILE%\.cache\vlie\wasm` on Windows, and
`$HOME/.cache/vlie/wasm` elsewhere). Unlike general caches, it does not
fall back to the shared system temporary directory; when no private user
cache root is configured, `ExtensionHosts` fails closed to uncached
compilation from source.

Each entry is stored at `<key-hex>.cwasm`, where `<key-hex>` is the
lowercase SHA-256 of the byte sequence consisting of the domain tag
`vlie-wasm-cache-v1` followed by a zero byte, the pack's pinned SHA-256
content hash, the `wasmtime` version's UTF-8 byte length as a
little-endian 64-bit integer and its UTF-8 bytes, and a SHA-256 hash of
`Engine::precompile_compatibility_hash()` (target triple, Cranelift and
ISA flags, tunables, enabled WebAssembly features, and module version)
together with all host-configured `Engine` settings (`consume_fuel`,
`memory_init_cow`, `epoch_interruption`,
`cranelift_nan_canonicalization`, `relaxed_simd_deterministic`,
`shared_memory`, `concurrency_support`, `max_wasm_stack`,
`wasm_backtrace_max_frames`, and `wasm_features`). Changing any of those
engine settings or upgrading `wasmtime` produces a distinct key and
misses stale artifacts.

Each cached file begins with an 80-byte envelope (`VLIECW01` magic,
32-byte key digest, 32-byte payload SHA-256, and 8-byte little-endian
payload length) followed by the serialized component bytes from
`Component::serialize`. On Unix, newly created cache directories use
mode `0700` and cache files use mode `0600`; both reads and writes
require the cache directory to be a non-symlink directory owned by the
current effective UID with no group or world write bits
(`mode & 0o022 == 0`), and reads open the entry with
`O_NOFOLLOW | O_NONBLOCK` and verify that the opened descriptor is a
regular file owned by the current effective UID with no group or world
write bits. On Windows, reads open with `FILE_FLAG_OPEN_REPARSE_POINT`
and `FILE_FLAG_BACKUP_SEMANTICS` to inspect the opened handle and refuse
reparse points while relying on the private `%LOCALAPPDATA%` directory
permissions. On all platforms, reads and writes enforce a 64 MiB cap
(`MAX_CACHED_BYTES`), and reads verify regular-file type and the full
envelope and payload SHA-256 before calling
`unsafe { Component::deserialize }`. Deserialized components still pass
import checking and linker pre-instantiation before admission. A
missing, unreadable, non-regular, unsafe-permission, truncated,
tampered, mismatched, or undeserializable entry falls back to compiling
from the verified binary component and, when the cache directory is
private and writable, rewrites the entry atomically by writing a
temporary file in the same directory and renaming it into place. Refused
components are never written to the cache, and cache write failures log
a warning without failing pack admission.

## Failure paths

`WasmHost::load` refuses incompatible versions, invalid binaries,
duplicate identities, digest mismatches and unresolved or incompatible
imports. A refusal names the pack and its reason, including the import
on a link failure, and leaves previously admitted packs available. A
call checks cancellation before looking up the pack id, and a call that
exhausts fuel, passes a resource limit, exceeds store handle slots, or
traps returns a failure naming the pack and rule. Count-limit and
handle-limit errors name the limited entity, and unexpected Wasmtime
failures log their cause chain. Declaration analysis reports this
failure as `J33058 ExtensionFailed` at the class name, with warning
severity. A cancelled call unwinds on the host after its store has been
dropped.

## Verification

| Behavior                                                                                 | Test                                                                              |
| ---------------------------------------------------------------------------------------- | --------------------------------------------------------------------------------- |
| The WIT types and the Rust model match, in both directions                               | `tests/crates/vlie-extension-abi-tests/tests/it/wit.rs`                           |
| The package version is `API_VERSION`                                                     | `tests/crates/vlie-extension-abi-tests/tests/it/wit.rs`                           |
| The world's host functions are a pinned list, with no export                             | `tests/crates/vlie-extension-abi-tests/tests/it/wit.rs`                           |
| Same major and older minor accepted; newer minor or other major refused                  | `tests/crates/vlie-extension-abi-tests/tests/it/version_contract.rs`              |
| A change under `wit/` selects the `vlie-extension-abi` and `vlie-extension-wasm` tests   | `tests/crates/vlie-xtask-tests/tests/verify_contracts/scope.rs`                   |
| Binary admission counts nested containers, structured expressions and expanded instances | `tests/crates/vlie-extension-wasm-tests/tests/wasm_contracts/admission.rs`        |
| Engine settings, store freshness, fuel accounting, limits, and cancellation              | `tests/crates/vlie-extension-wasm-tests/tests/wasm_contracts/host.rs`             |
| Forbidden imports, tampered binaries, and the reviewed linker                            | `tests/crates/vlie-extension-wasm-tests/tests/wasm_contracts/host.rs`             |
| Every semantic import checks cancellation and returns no answer when unavailable         | `tests/crates/vlie-extension-wasm-tests/tests/wasm_contracts/semantic_imports.rs` |
| Failed packs produce warnings while other extensions continue                            | `tests/crates/vlie-workspace-extensions-tests/tests/it/wasm_extensions.rs`        |
| Cache envelopes bind the complete payload and reject malformed entries                   | `tests/crates/vlie-extension-wasm-tests/tests/wasm_contracts/cache.rs`            |
| Second load of a cached pack deserializes without recompiling                            | `tests/crates/vlie-extension-wasm-tests/tests/wasm_contracts/host.rs`             |
| Changing an engine setting or `wasmtime` version misses the cache                        | `tests/crates/vlie-extension-wasm-tests/tests/wasm_contracts/host.rs`             |
| Truncated, tampered, unreadable, mismatched, or undeserializable entries fall back       | `tests/crates/vlie-extension-wasm-tests/tests/wasm_contracts/host.rs`             |
| Unsafe or unwritable cache directories fail closed to source compilation                 | `tests/crates/vlie-extension-wasm-tests/tests/wasm_contracts/host.rs`             |
| Concurrent cache loads never observe partial files                                       | `tests/crates/vlie-extension-wasm-tests/tests/wasm_contracts/host.rs`             |
