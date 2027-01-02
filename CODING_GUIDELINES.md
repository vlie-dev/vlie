# Coding guidelines

These rules say how Vlie's Rust code is written. They apply to every
workspace crate: the thin `vlie` client in `src/`, the grouped library
and binary crates under `crates/<group>/` (including
`crates/app/vlied`), and the test crates under `tests/crates/`. Salsa
value rules live in SPC-0110, test conventions in
`TESTING_GUIDELINES.md` and the verification tiers in
[WORKFLOW.md](WORKFLOW.md). Use the
[Rust Style Guide](https://doc.rust-lang.org/style-guide/), [rustdoc
book][rustdoc-book], and
[Clippy documentation](https://doc.rust-lang.org/clippy/) for general
conventions and tool behavior.

Formatting and Clippy failures stop a change at the verification gate
and in CI. The `[workspace.lints.clippy]` table in the root `Cargo.toml`
and root `clippy.toml` turn the rules a lint can check into Clippy
failures: an `#[allow]` anywhere (`allow_attributes`), an `#[expect]`
without a reason (`allow_attributes_without_reason`), an `unsafe` block
without a `// SAFETY:` comment (`undocumented_unsafe_blocks`), a
`pub unsafe fn` without `# Safety` (`missing_safety_doc`), an
`.unwrap()` outside a test (`unwrap_used`), a leftover `dbg!`, `todo!`,
or `unimplemented!`, `std::mem::forget` (`mem_forget`),
`std::process::exit` outside `fn main` (`exit`), stdout/stderr printing
in library crates (`print_stdout`, `print_stderr`), banned standard maps
and poisoning locks (`disallowed_types`), `Type::new_raw`,
`TypeId::new_raw` and the unchecked slice and string accessors
(`disallowed_methods`), an enum whose largest variant is more than 128
bytes bigger than its second largest (`large_enum_variant`,
`enum-variant-size-threshold`, so the cold oversized variant is boxed),
an error type of 128 bytes or more (`result_large_err`), a parameter
taken by value that the function never consumes
(`needless_pass_by_value`), redundant clones and copies
(`redundant_clone`, `cloned_instead_of_copied`,
`inefficient_to_string`), and non-idiomatic control flow or statement
endings (`manual_let_else`, `semicolon_if_nothing_returned`). Review
catches a break of the other rules, as [WORKFLOW.md](WORKFLOW.md#review)
describes under "Review".

Generic Rust advice assumes code where a panic is a bug, a lock guards
plain data and global state is a mistake. In Vlie a Salsa query unwinds
on every cancellation, a lock held across a query call can deadlock
against Salsa, and a few process-global memos are deliberate. Where a
general Rust guide, a skill or your own habit disagrees with a rule
here, the rule here wins.

## Naming and formatting

- Name workspace crates `vlie-{layer}`.
- Use no abbreviation in an identifier beyond those the domain uses
  widely, such as `cst`, `ast`, `lsp`, `vfs` and `ir`.
- Name no type `*Manager`, `*Helper` or `*Util`, and drop the module's
  name from an item inside it (`parser::Options`, not
  `parser::ParserOptions`), because the path already says it. `*Data`
  and `*Info` stay, as they name a layer's record in the rust-analyzer
  convention Vlie follows.
- Prefix a conversion `as_` only when it borrows for free, `to_` when it
  allocates or computes, and `into_` when it consumes `self`, because
  readers and `clippy::wrong_self_convention` trust the prefix to state
  the cost.
- Write a single-argument conversion that can't fail as `From`, one that
  can fail as `TryFrom` and text parsing as `FromStr`, and never a
  `From` that panics or returns a sentinel. Keep a named `from_*`
  constructor for a conversion that takes more arguments or one specific
  encoding.
- Name typed-AST accessors and traits for the user who customizes Vlie,
  because they are public API.
- Use `vlie` for crate, binary, module, environment-variable and
  configuration names.
- Format with `cargo fmt` and the standard configuration. The repository
  has no `rustfmt.toml`.
- Keep lines to at most 100 characters. `cargo fmt` leaves a long string
  literal or comment in place, so review catches those.
- Group imports as `std`, `core`, external crates, `crate::`, then
  `self` and `super`, with one blank line between groups and one `use`
  per line.
- Order derives as `Copy, Clone, Debug, PartialEq, Eq, Hash`.

## Modules, visibility and documentation

- Organize modules by domain or feature, and add no catch-all file such
  as `structs.rs` or `traits.rs`.
- Keep a hand-written source, test or fixture file to 300 to 800 lines,
  and split one that approaches 800 lines along its logical boundaries;
  keep individual functions concise (target at most ~100 lines) and
  never leave an undeclared or orphaned `.rs` file in `src/`. Files
  `cargo xtask codegen` generates are exempt.
- Start every item private, and promote it to `pub(super)`, `pub(crate)`
  or `pub` only when a caller needs it.
- Give every `pub` item a `///` doc comment and every public module a
  `//!` doc comment.
- Open a doc comment with one sentence that says what the item does for
  its caller, never a restatement of its name, because that sentence is
  what rustdoc's index and a hover show. "Gets the length." tells the
  reader nothing the signature didn't.
- Document the contract: what the caller passes, gets back and can rely
  on. If you could rewrite the body without changing the doc, the doc is
  right, because a doc that narrates the implementation goes wrong at
  the first refactor.
- Add a `# Errors` section to a public function at a crate boundary that
  returns `Result`, and a `# Panics` section to one that can panic,
  because the caller has nowhere else to read either.
- Link an item from a doc comment as ``[`Item`]``, not in bare
  backticks, because CI builds the docs with `-D warnings` and a renamed
  item then fails the build where a bare name would go stale silently.
- Give a magic number a named `const` whose doc says why it has that
  value and what changing it does, because nobody can safely change a
  number whose reason nobody recorded.
- Leave no migration breadcrumb comment, such as "ported to gold files"
  or "see X", after a move or replacement.
- Add no `TODO` or `FIXME` comment without a linked issue.

## Design economy

- Add a dependency, crate, trait, error variant, Salsa query or protocol
  surface only when the design requires it.
- Prefer plain, explicit Rust to clever generic code.
- Before you add a type for a concept, look for the one the workspace
  already has, such as `vlie_core::Language`, `FileId` or
  `SourceRootId`, and say in the commit why a second one is needed if
  you add it, because two types for one concept need a conversion at
  every boundary between them.
- Take a closure with the loosest bound (`FnOnce`, then `FnMut`, then
  `Fn`) before you define a one-method trait, model a closed set of
  actions or declaration origins as a closed `enum` rather than
  `Box<dyn Trait>` or `Arc<dyn Trait>`, and add a visitor trait only for
  several passes over a heterogeneous tree, because a named pattern
  costs a type every reader has to learn and a `dyn` object blocks
  exhaustive matching and adds indirection.
- Never heap-allocate a closure (`Box<dyn FnOnce(...)>`) per AST/HIR
  node on a walk hot path; push a small, closed `enum` step onto an
  explicit `Vec` stack so traversals stay zero-allocation and
  stack-safe.
- Walk arbitrary user-controlled trees, supertypes and type graphs with
  an explicit `Vec` worklist and cycle guard rather than unbounded call
  recursion, because adversarial or deeply nested source files must
  never overflow the stack (`REQ-9889`).
- Encode an invariant in the type system only when breaking it is a bug
  class Vlie has had or can plausibly have, and use a typestate only for
  a small, fixed state machine, because type-level modeling costs error
  messages, generic parameters and a harder refactor.
- Write a `macro_rules!` macro only for a variadic interface, one impl
  per type from a list, or parallel definitions that must stay in sync,
  such as the `diagnostics!` table. Bind each `expr` argument once, use
  the narrowest fragment specifier, and keep `return`, `?` and `break`
  out of the expansion unless the caller names their target, because a
  macro hides control flow and double evaluation from the call site.
- Add `#[inline(always)]`, a profile change or `unsafe` for speed only
  with a measurement cited in the commit, because the knob is one line
  and its proof is the part a reviewer can't redo.
- Leave a comment beside code a measurement proved hot, naming the
  measurement, and measure again before you simplify code that carries
  one, because the next editor otherwise tidies the speed away.

## Types and signatures

- Take an enum for a parameter callers pass as a literal, never a `bool`
  or an `Option<bool>`, because `lower(rule, None, false, true)` hides
  three decisions and still compiles with two of them swapped.
  Independent flags on a stored record can stay `bool` fields or a
  bitset.
- Group four or more related parameters into a named struct before you
  reach for `#[expect(clippy::too_many_arguments)]`, because a run of
  same-typed arguments swaps without a compile error and the struct
  names what travels together.
- Parse a closed set of strings from a configuration file, the project
  model or a protocol message into an enum at the trust boundary, and
  compare no string literal against it after that, because a typo in
  `"kotlin"` compiles and a missed `match` arm doesn't. Keep the wire
  spelling with `#[serde(rename)]`, because the configuration format is
  public API.
- Wrap a value in a newtype, not a type alias, when mixing it with
  another value of the same representation is a bug, such as a source
  name and a binary `$` name that are both `SmolStr`, because an alias
  is the same type and a swap compiles.
- Keep the field of a newtype that carries an invariant private and
  build it only through a checked constructor, because a public field
  lets a struct literal skip the check. A plain ID newtype with no
  invariant can stay `pub struct X(pub u32)`.
- Represent absence with `Option`, never with a sentinel such as
  `u32::MAX`, `-1` or `""`, because the compiler can't tell a sentinel
  from a real value. Use `Option<NonZeroU32>` where the `Option` must
  stay the size of the integer.
- Replace two fields whose doc says one is valid only when the other is
  set, or two `Option` fields of which exactly one is `Some`, with an
  enum whose variants carry only their valid data, because the comment
  is then the only thing that stops the bad state.
- After a type change makes a state unrepresentable, delete the runtime
  check, the branch and the test that guarded it, because a leftover
  check tells the next reader the state can still occur.
- Prefer `let ... else` and Rust 2024 `if let` chains for early returns
  and guards over deeply nested `match` or `if let` pyramids, because
  flat control flow keeps the happy path at the left margin.
- Keep hot value types and `enum` variants compact: `Box` cold or
  oversized variant payloads (beyond ~64 bytes), and pin the size of hot
  types (`DefId`, `Type`, `Expr`, `Token`, step enums) with a
  compile-time `const _: () = assert!(size_of::<T>() <= N);` check so an
  accidental size regression fails at compile time.
- Return a struct with named fields once a tuple is a return type and a
  member's meaning isn't obvious from its type, because `.1` on
  `(TypeId, u32)` doesn't say the `u32` is a member index.
- Hold a filesystem path as `PathBuf` or `&Path`, because an OS path
  need not be UTF-8. Keep a `String` only for the serialized,
  workspace-relative form in `.vlie/project.json`.
- Spell out the overflow behavior with `wrapping_`, `checked_` or
  `saturating_` on arithmetic over a Java or Kotlin constant or an
  input-derived offset, because plain `+` panics in debug builds and
  wraps in release builds, while JLS integer arithmetic wraps by rule.
- Narrow an integer that came from a class file, Kotlin metadata, an LSP
  request or a configuration file with `TryFrom`, and report the
  failure. Keep `as` for a widening or for a narrowing a local bound
  proves, with a comment naming the bound, because `as` truncates
  without a word.
- Implement `Deref` only for a type that points to its target, never to
  forward a wrapper's methods, because auto-deref then exposes the inner
  API and skips what the wrapper adds.
- Implement Java and Kotlin character, number and string rules, such as
  identifier characters, whitespace, line terminators and literal
  ranges, with Vlie's own tables, such as
  `crates/base/vlie-core/src/java_charset.rs`, and never with a Rust
  `std` predicate or parser unless a fixture proves the two agree,
  because Rust and the JDK follow different Unicode versions and literal
  grammars.

## Ownership

- Explain every `.clone()` of a value that isn't `Copy`, an `Arc`, a
  `SmolStr` or an interned ID in one sentence that isn't "the borrow
  checker complained", because a clone made to silence an error creates
  a second value whose changes never reach the first. Cloning an
  `Arc`-backed handle, a database included, copies one pointer and needs
  no reason.
- Before you clone or add shared ownership, try in order: end the borrow
  earlier, split the expression into typed `let` steps, destructure or
  split the struct, and only then change who owns the value, because
  each earlier step keeps one owner.
- Take a parameter by value only when the function stores, sends or
  consumes it, and never take `&T` to clone it inside, because a caller
  who already had an owned value then pays for a copy.
- Move a value out of a `&mut` with `mem::take`, `mem::replace` or
  `Option::take`, because cloning it copies a value that is about to be
  overwritten.
- Model a graph or a back-pointer with indices into an arena
  (`la_arena::Idx`) or an interned ID, never with `Rc` and `Weak`,
  because a Salsa value may hold no `Rc` and an arena can't leak a
  cycle.
- Share an immutable sequence as `Arc<[T]>` and a string as `Arc<str>`,
  never as `Arc<Vec<T>>` or `Arc<String>`, because the wrapped form
  costs a second allocation and a second pointer hop on every read.
- Query maps and indexes without allocating throwaway keys (borrow
  `&str`, use `hashbrown::Equivalent`, or return `Cow<'_, str>`), and
  preallocate with `Vec::with_capacity` or
  `FxHashMap::with_capacity_and_hasher` when the size is known, because
  per-lookup heap allocations dominate analysis profiles.

## Salsa queries and incremental hygiene

Salsa rules live in detail in `SPC-0110`; these invariants hold in every
crate that defines or calls a tracked query:

- Keep every `#[salsa::tracked]` function pure: perform no disk writes,
  network I/O or wall-clock reads inside a tracked query, because Salsa
  may re-execute, cancel or skip queries across threads and revisions.
  Flush caches explicitly at driver or prefetch boundaries.
- Give every cycle-free body-level, CST, stub or LSP tracked query a
  bounded `lru = N` cap so workspace memory stays bounded on large
  repositories, and **never** attach `lru` to a query that can
  participate in a cycle with `cycle_initial`/`cycle_fn` (nor let a
  cyclic query call an `lru` query), because evicting a memo
  mid-fixpoint triggers `PropagatedPanic`.
- Never intern ephemeral per-body values (such as unsolved inference
  variables or call-local captures) into a global `#[salsa::interned]`
  table, because interned Salsa tables never evict, even across
  `gc_sweep()`. Keep transient state in body-local arenas (`InferTy`).
- Derive structural `PartialEq` over fine-grained tracked inputs
  (`file_header`, `class_item`) instead of pointer equality
  (`Arc::ptr_eq`) on query outputs, because pointer equality defeats
  Salsa backdating and cascades invalidation across untouched
  declarations.
- Treat `#[salsa_value(unsafe(non_salsa_values))]` as a last resort
  (#119) with a named blocker; prefer `Copy` interned IDs and typed
  arena indices.

## Errors

- Define library error types with `thiserror`, and use `anyhow` only at
  binary entry points.
- Return no `Result<_, String>` from a library function, because a
  caller can neither branch on a string nor follow its source chain.
- Split an error enum by what the caller does about each variant, and
  merge variants every caller handles alike, because a variant per raise
  site makes callers match on detail they ignore.
- Write an error's `Display` message as its own layer's fact, in
  lowercase with no trailing period, and leave the cause to `#[source]`
  without interpolating `{source}`, because a chain printer then shows
  the cause twice.
- Call `.unwrap()` only in tests.
- Call `.expect("invariant: ...")` only where the invariant is proven,
  and name in the message the invariant that broke ("a
  `KT_SAFE_ACCESS_EXPR` callee always has a receiver"), not the
  operation ("expected resolved call"), because the next person to debug
  it needs the assumption.
- Never `unwrap` or `expect` a CST child, token or typed-AST cast in a
  lowering, resolution or analysis pass. Treat a missing child as a
  malformed tree and lower it to a `Missing` or poison value, because a
  recovered tree omits any child the grammar calls mandatory (SPC-0200).
- Check an internal invariant too costly for release builds with
  `debug_assert!`, and never assert on a condition user code can break,
  because every source file reaches the analyzer and the analyzer must
  not panic on one (SPC-0100).

## Panics and cancellation

Salsa cancels a query by unwinding with a `salsa::Cancelled` payload, so
every call into a tracked function is a point where your code can
unwind. Release builds keep `panic = "unwind"` for this reason.

- Call `catch_unwind` only at an isolation boundary the record names:
  the check driver's unit of work, the LSP executor's run, or a
  per-provider isolation such as REQ-1460. Never use it as error
  handling inside a pass, because a pass returns a poison value and a
  diagnostic.
- Inside a query or a pass, re-raise every `salsa::Cancelled` payload,
  `PropagatedPanic` included, with `resume_unwind` before you treat the
  payload as a panic, as
  `crates/ide/vlie-ide-decorations/src/inlay_hints.rs` does, because a
  caught cancellation becomes a stale answer memoized for a revision
  that no longer exists. Only the outermost boundary decides whether a
  `PropagatedPanic` echoed a cancellation, through
  `vlie_lsp::cancellation::is_cancellation` and `is_propagated`.
- Give every `AssertUnwindSafe` a comment saying why no state the
  closure captures is read after an unwind, because the wrapper turns
  off the only compile-time check on what a caught panic leaves
  half-updated.
- When a tracked function catches a panic that isn't a cancellation and
  returns a fallback, log it at `warn` with the file, because Salsa
  memoizes the fallback for the whole revision and the panic won't recur
  to be noticed.
- Do the fallible work and every tracked-function call first, and update
  shared state, such as a static memo, a counter or a `Mutex`-guarded
  map, in steps that can't panic last, because a cancellation can unwind
  out of any query call and leave a half-written update behind.
- Keep `Drop` from failing and from blocking, and put fallible or slow
  teardown in an explicit method that returns `Result`, because a panic
  in `drop` during an unwind aborts the process.
- Never let a Rust panic or `salsa::Cancelled` unwind across an FFI or
  WASM host boundary (`extern "C"`, `wasmtime` host imports): wrap every
  host callback in `catch_unwind`, convert cancellation into a host trap
  carrying the payload, and call `resume_unwind` back on the Rust side,
  because unwinding across FFI is undefined behavior or aborts the
  process.
- Bind a guard to a named variable such as `_depth`, never `let _ =`,
  and end it early with `drop(guard)` or a block, because `let _` drops
  it on the same line and its cleanup runs before the work it guards.

## `unsafe`, concurrency and conditional compilation

- Use `unsafe` only when a benchmark proves the need, never for
  ergonomics alone.
- Put a `// SAFETY:` comment that explains the memory invariant
  immediately before every `unsafe` block, and make it true because of a
  check in the safe code just before the block, never because of what
  today's callers happen to pass, because soundness belongs to the
  function's signature.
- Never `transmute` an integer into an enum. Convert with a bounds check
  or a `match`, because a value with no variant is undefined behavior
  the moment it exists.
- Never write `unsafe impl Send` or `unsafe impl Sync` to satisfy a
  bound the compiler rejected, because the database is deliberately not
  `Sync` and the error means the design shares something it mustn't.
- Assert at compile time that a type that crosses threads stays `Send`,
  and `Sync` where it must, as `crates/vlie-salsa/src/db.rs` does with
  `assert_send_sync`, because one new field can remove an auto trait
  silently.
- Name what makes each use of interior mutability thread-safe in a
  comment.
- Release every `Mutex` or `RwLock` guard before you call a tracked
  function, because a cancellation unwinds out of the call with the
  guard held, and a thread waiting on that lock deadlocks against
  Salsa's own wait for the query.
- Use `parking_lot::Mutex` and `parking_lot::RwLock` (never
  `std::sync::Mutex` or `std::sync::RwLock`, which `clippy.toml` bans
  via `disallowed_types`), because a Salsa cancellation unwinds through
  a lock holder and would poison a `std::sync` lock without any bug,
  while `parking_lot` locks never poison and support `const` static
  initialization without `OnceLock`. Keep guarded state consistent
  across unwinds by performing fallible or query work before taking the
  lock.
- Key a process-global memo on a fingerprint of everything that decides
  its value, and read no Salsa input inside it, because Salsa can't
  track a value it never sees. The stub memos in
  `crates/frontend/vlie-library-index/src/queries.rs` are the model.
- Clone one database handle per worker on the parent thread and move it
  in, and never share `&db` with a worker, because the database is never
  `Sync`.
- Run analysis only on a pool built with
  `vlie_common::depth::stack_size()`, such as the check driver's rayon
  pool or the LSP analysis runtime, never on rayon's global pool, a bare
  `std::thread::spawn` or tokio's blocking pool, because the recursion
  budget assumes that stack and a default one overflows on a deeply
  nested file.
- In `vlie-lsp`, read the database only through `on_snapshot` and
  `on_document`, never in an `async fn` or on the main loop, and hold no
  snapshot across an `.await` or in a queue, because an edit waits for
  every snapshot to drop and a snapshot parked in a task deadlocks the
  server.
- Give every channel a capacity and say what a full channel means,
  because an unbounded channel turns a throughput problem into a memory
  problem.
- Never use `debug_assertions` as a feature gate. Gate Cargo features
  with `#[cfg(feature = "...")]`, keep each feature additive, and gate
  whole items, never a single struct field or trait method.
- Put OS-specific behavior behind a trait in a dedicated `sys` module.

## Lints and collections

- Suppress a lint on one item with
  `#[expect(clippy::lint_name, reason = "...")]`, because `expect` fails
  once the code it excused changes and the reason travels with it. Use
  `expect` in generated code and macro output too, because the workspace
  denies `allow_attributes` and an `#[allow]` fails Clippy wherever it
  appears.
- Use `FxHashMap` and `FxHashSet` (never `std::collections::HashMap` or
  `HashSet` in library crates), and `IndexMap` or `BTreeMap` where
  deterministic iteration or insertion order matters.
- Keep `[lints] workspace = true` in the root `Cargo.toml` and every
  workspace member crate so `[workspace.lints.clippy]` remains the
  single source of truth. Every workspace crate denies
  `allow_attributes`, `allow_attributes_without_reason`,
  `undocumented_unsafe_blocks`, `dbg_macro`, `todo`, `unwrap_used`,
  `disallowed_types`, `disallowed_methods`, `print_stdout`,
  `print_stderr`, `unimplemented`, `large_enum_variant`,
  `result_large_err`, `redundant_clone`, `cloned_instead_of_copied`,
  `inefficient_to_string`, `needless_pass_by_value`, `manual_let_else`,
  `semicolon_if_nothing_returned`, `missing_safety_doc`, `mem_forget`,
  and `exit`, paired with root `clippy.toml`
  (`allow-unwrap-in-tests = true`, `allow-print-in-tests = true`,
  `enum-variant-size-threshold = 128`, which measures how many bytes an
  enum's largest variant exceeds its second largest by,
  `disallowed-methods` for `Type::new_raw`, `TypeId::new_raw` and the
  unchecked slice and string accessors `get_unchecked`,
  `get_unchecked_mut`, `from_utf8_unchecked` and
  `from_utf8_unchecked_mut`, and `disallowed-types` banning
  `std::collections::{HashMap, HashSet}` and
  `std::sync::{Mutex, RwLock}`). Library crates, test harnesses and the
  library halves of the command-line packages satisfy `print_stdout` and
  `print_stderr` with zero suppressions; only the three CLI binary crate
  roots (the `main.rs` of `vlie-xtask`, `vlie-bench` and `vlie-oracle`)
  declare crate-root `#![expect(clippy::print_stdout, reason = "...")]`
  and `#![expect(clippy::print_stderr, reason = "...")]`, so a module
  that prints belongs to a binary, and a library returns what its caller
  must show. `vlie`, `vlied`, and `vlie-source-conformance-corpus`
  declare neither: they write through explicit I/O at command
  boundaries. Where an external protocol type requires a banned `std`
  type at a wire boundary, annotate that exact site with
  `#[expect(clippy::disallowed_types, reason = "...")]`.
- Never let the iteration order of an `FxHashMap` or `FxHashSet` reach
  output, a gold file, a diagnostic order or a winner chosen among
  equals: sort first, or use an `IndexMap`, because hash order then
  becomes behavior that changes from run to run.
- Make `PartialEq`, `Eq`, `Hash` and `Ord` agree: derive them together,
  or compare and hash exactly the same fields by hand, because maps,
  sorting and Salsa's backdating all assume equal values hash and order
  alike.
- Store identifier strings as `SmolStr`, and build a formatted one with
  `format_smolstr!`, because `SmolStr::new(format!(..))` allocates a
  `String` the short form never needs.
- Append to a `String` with `write!` or `writeln!`, not
  `push_str(&format!(..))`, because the latter allocates a throwaway
  string each time.
- Use `Vec<T>` by default, and `SmallVec` only for small allocations on
  a hot path.

## Input boundaries

- Validate a configuration or project file while you deserialize it,
  with `#[serde(try_from = "Raw...")]` or a parse into the domain type,
  because a bad value then fails at the read with its position and not
  at first use.
- Set `#[serde(deny_unknown_fields)]` on every type a user writes by
  hand, such as `.vlie.toml` and `.vlie/project.json`, and leave it off
  payloads from producers Vlie doesn't control, such as LSP clients and
  build-tool output, because a typo ignored silently is a support ticket
  and a rejected new field breaks a client.
- Index, slice or narrow an offset from an LSP request, a class file or
  a configuration file only through `get` or `try_from`, because the
  same input panics in debug builds and corrupts data in release builds.
- Treat persisted binary artifacts (LMDB memory-mapped slices, `.cwasm`
  precompiled modules, `.class`/`.klib` archives) as untrusted input:
  verify format version, target/CPU compatibility, bounds and checksums
  before any `unsafe` deserialization or unchecked read.

## Logging

- Log through `tracing` alone, and print with `println!` or `eprintln!`
  only in the `vlie` and `vlied` binaries and the `xtask`, corpus, bench
  and oracle tools, because a library writing to stderr writes to a
  channel the LSP client may own.
- Install subscribers in the executing binary (`src/main.rs` for local
  client commands, `crates/vlied/src/logging.rs` for the engine),
  because the global subscriber belongs to the application.
- Pass values as named fields, `warn!(path = %path, "sync failed")`, not
  interpolated into the message, because a field can be filtered and an
  interpolated string can't.
- Log an error once, where it's handled, with its source chain, because
  a log at every layer turns one failure into several.
- Emit no event inside a per-node or per-call-site loop, and compute no
  argument eagerly for a disabled `debug!`, because the check alone
  costs time on every iteration of the analysis hot path.

## License headers

First-party source files carry `SPDX-FileCopyrightText` and
`SPDX-License-Identifier: Apache-2.0` in the leading comment. Use the
comment syntax of the source file.

```rust
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
```

Use the collective notice for project source. Preserve existing dates
and attribution when editing a file. Credit each author once in
[CONTRIBUTORS.md](CONTRIBUTORS.md) using their preferred public name.
Git history and pull requests record who made individual changes.

Run `mise run add-license-headers` after adding source files. It fills
missing tags and uses the current UTC year for new team notices. Review
any existing attribution or license notice the command reports. Pass
`-- --copyright "<notice>"` to supply a different notice when it applies
to the files being updated.

Run `mise run license-headers` to check the worktree. The pre-commit
hook checks the staged regular-file blobs without editing the index, and
CI checks the full source tree. The check rejects a malformed index
listing, and reports inaccessible regular source files and failed header
writes as errors. AST codegen emits its own headers, so regenerate the
output with `cargo xtask codegen`.

Keep third-party source, corpus inputs, and byte-sensitive fixtures
under their existing license and attribution arrangements. Retain the
accompanying license files and notices when redistributing third-party
material, and follow [CLEAN_ROOM.md](CLEAN_ROOM.md) for source
provenance.

## Dependencies and toolchain

- **Evaluate existing crates before building custom infrastructure
  (build vs. buy with explicit trade-offs)**: before writing non-trivial
  infrastructure from scratch (IPC/framing, Git index/worktree reading,
  WASM/WIT hosting, HTTP downloading, diffing, hashing, archive codecs,
  concurrency primitives, or protocol adapters), survey mature, actively
  maintained Rust crates on `crates.io` first and record the trade-offs
  in the ADR or PR description: maintenance health, license
  compatibility (Apache-2.0/MIT/BSD/ISC per `deny.toml`), transitive
  dependency/compile-time cost, binary size, allocation/hot-path
  performance, and compatibility with Vlie's Salsa cancellation
  (`unwind`), determinism, and zero-JVM invariants. Prefer a proven
  crate when it fits those constraints; build in-house only when a
  concrete measured trade-off (such as compiler-specific CST/HIR
  invariants, hot-path memory layout, or unacceptable dependency bloat)
  justifies owning the code.
- Justify every new crate dependency in the commit message or the pull
  request description. State its license, whether it is maintained,
  whether it runs code at build time through a `build.rs` or a proc
  macro, and whether `cargo tree -d` shows a new duplicate, because each
  crate adds authors Vlie trusts with the build machine.
- Depend on no alpha, beta or release-candidate version of a crate, and
  track the latest stable release.
- Write a version requirement as a bare caret lower bound, never `*`,
  and use `=` only for companion crates that release in lockstep,
  because a wildcard hands the build to whoever publishes next.
- Use one version of each crate across the workspace.
- Give a `[patch.crates-io]` entry a comment naming the bug or advisory
  and the release that lets you delete it, because an unexplained patch
  outlives its reason.
- Run `cargo deny check` after any change to `Cargo.lock`, a manifest or
  `deny.toml`, because CI runs it on those changes and `deny.toml` holds
  the allowed licenses, sources and every accepted advisory.
- End every security advisory or unmaintained-crate notice in a
  decision: upgrade, replace, patch or accept, with the reason. Decide
  by whether Vlie reaches the affected code
  (`cargo tree --invert <crate>`), because a parser bug in build tooling
  and one on the LSP input path are different risks.
- Pin the Rust toolchain to the latest stable release in
  `rust-toolchain.toml`, which CI reads, because an unpinned channel
  lets a new Rust release fail the gate on `main` with no commit to
  blame. Move the pin to each new stable release in its own `chore`
  commit that also fixes the lints it brings, so they never land inside
  the change under review. Declare `rust-version` in
  `[workspace.package]` and inherit `rust-version.workspace = true` in
  every workspace crate so `cargo install` enforces the minimum
  supported Rust toolchain (`REQ-0966`). The `msrv` job in
  `.github/workflows/code-checks.yml` builds `vlie` and `vlied` with
  that declared toolchain. Keep `rust-version` at or below the
  `rust-toolchain.toml` pin, and raise it only when a language feature,
  standard library API, or dependency requires a newer compiler.

## Advice Vlie doesn't follow

General Rust guides give advice written for crates published on
crates.io. Vlie publishes none, so these rules don't apply here:

- `#[non_exhaustive]` on a workspace type, because it forces a `_` arm
  in every other crate, and that arm hides the compile error that
  catches an unhandled new variant, such as a new diagnostic kind.
- A deprecated alias for a renamed Rust item, because every caller lives
  in the workspace and is updated in the same change, and the alias is a
  shim that keeps the old path alive.
- Keeping `Arc` out of public signatures, because SPC-0110 makes queries
  return `Arc`-backed values.
- Generic parameters such as `impl AsRef<Path>` or `impl Into<String>`
  by default, because Vlie prefers plain signatures and every generic is
  compiled once per caller type.
- A second snapshot or test-case library such as `insta` or `rstest`,
  because gold fixtures and `expect_test` already cover what they do.

## CI caches

The repository's GitHub Actions caches share a 10 GB budget, including
old revisions. A missing or stale entry only costs build or download
time. Test results are never cached. Each family of keys has a quota in
`crates/vlie-xtask/src/ci/caches.rs`: after a push to `main`,
`cargo xtask ci retire-caches` keeps that many of the newest ones and
deletes the rest. Add a new family there, or its caches are deleted.

| Family                 | What it holds                                                 | Who restores it                        | Who saves it                                     |
| ---------------------- | ------------------------------------------------------------- | -------------------------------------- | ------------------------------------------------ |
| `debug-sccache-v1-`    | Compiled crates of the debug build, at most 2 GiB             | `binaries.yml`                         | `binaries.yml` on `main`                         |
| `xtask-v1-`            | `xtask`, by the hash of its sources                           | `setup-xtask`                          | The first job that misses it, on any branch      |
| `test-env-v1-`         | The layers `runner`, `jdk` and `gold` of the test environment | The test jobs                          | `Prepare` of `build-and-test.yml`, on any branch |
| `editor-v1-`           | A pinned editor                                               | `setup-editor`                         | One job per editor on `main`                     |
| `npm-v1-`              | npm downloads                                                 | VS Code, Vim and grammar checks        | Those jobs on `main`                             |
| `v0-rust-`             | Cargo's dependency outputs                                    | `code-checks.yml` and `editor-zed.yml` | Those jobs on `main`                             |
| `maven-sync-tests-v1-` | The Maven repository of the sync tests                        | The crate job with Maven               | The same job on `main`                           |
| `bazel-*-v1-`          | The Bazel repository and the Android disk cache               | The crate job with Bazel               | The same job on `main`                           |
| `hikaricp-corpus-v1-`  | The HikariCP project and its Maven repository                 | `Parallel determinism`                 | The same job on `main`                           |
| `editor-e2e-maven-v1-` | The Maven repository of the end-to-end projects               | VS Code and Neovim end to end on Linux | VS Code end to end on `main`                     |
| `fuzz-corpus-v1-*`     | The minimized corpus of a fuzz target                         | `fuzz.yml`                             | `fuzz.yml` on `main`                             |

What a pull request or a merge group saves, no other run can read, so
only `main` saves. `xtask-v1-` and `test-env-v1-` are the exceptions:
the later jobs of the same run read what its first one saved. No release
job restores or saves a cache, and `setup-editor` takes `cache: false`
there.

`binaries.yml` first looks for an exact build of the same commit,
toolchain, runner image, flags and content. Its artifacts expire after
one day and don't count against the budget. `SPC-0790` describes which
runs may take it. A run that finds one compiles nothing and still runs
all of its tests. Without one, `binaries.yml` restores the compiler
cache of the toolchain and the commit, or the newest of the toolchain,
and compiles through `sccache` without incremental compilation. Test
harnesses, integration tests, binaries and build scripts compile in
full. A push to `main` that the merge queue has verified fills the
compiler cache and repeats no test.

## Verification

The verification table in [WORKFLOW.md](WORKFLOW.md) lists the tiers,
and `mise.toml` defines the local gate tasks. Before each commit, run
`mise run gate`, which checks formatting, Clippy, rustdoc, the build,
workflow lint, Markdown lint and prettier and the generated files, and
then the tests of the crates or gold themes the change touches. A change
to analysis also runs `cargo nextest run -p vlie-testsuite`, whose
counts, coverage and requirement tests cross crates. A failing local
check blocks the commit: fix the change and run the check again, because
a failure that lands blocks everyone after it.

The merge queue runs the full test verb, that is the whole nextest
suite, the doctests and the whole gold suite. A pull request gets the
tests that the change can break most directly, as
[WORKFLOW.md](WORKFLOW.md) describes, and a failing job blocks it. Read
the verdict with `gh pr checks` and `gh run view --log-failed`, and run
the full suite locally only when the owner asks or a CI failure needs it
to reproduce, because a full local run repeats the queue's run of the
same commit.

Install the pre-commit hook with `mise run hooks`. It checks SPDX
headers and formatting on staged files. Run the full local verification
gate separately.

- Run project tasks through `mise run <task>`.
- Run the Markdown checks with `mise run lint-md`, `mise run fmt-md` and
  `mise run fmt-md-check`.
- Wrap Markdown prose at 72 columns with `mise run fmt-md`, never by
  hand, because a paragraph on one line conflicts with every other
  change to it. Write a link whose address doesn't fit as `[text][name]`
  with `[name]: address` at the end of the file.

## Releases

Vlie follows SemVer 2.0.0. Bump the version by what the release holds:

| Change in the release                                                                                            | Bump  |
| ---------------------------------------------------------------------------------------------------------------- | ----- |
| Breaking change to a public API (surfaces: `SPC-0785`), LSP capabilities, CLI flags, config format, Starlark API | MAJOR |
| New feature, capability or extension point that breaks nothing                                                   | MINOR |
| Only bug fixes, performance improvements or documentation                                                        | PATCH |
| Only `refactor`, `test`, `chore`, `build` or `ci` commits                                                        | None  |

A new required method on a trait users implement, such as a typed-AST or
Starlark-facing trait, breaks them, and a default body avoids the break.
A new variant in a serialized configuration enum or an LSP enum breaks
every reader that rejects unknown values, so count it as breaking unless
the format tolerates it.

While Vlie is `0.x.y`, a release may break a surface listed in
`SPC-0785` only with a Breaking entry in its changelog section.

Prepare a release in this order:

1. Close every issue in the milestone or move it, then close the
   milestone. An open issue blocks preparation and tagging.
2. Move the `Unreleased` entries in `CHANGELOG.md` into a section for
   the new version, grouped under Breaking, Added, Changed, Deprecated,
   Removed, Fixed and Security. Do the same for
   `editors/vscode/CHANGELOG.md`, which ships in the VSIX.
3. List every breaking change under the Breaking heading (`REQ-0806`).
4. Bump the workspace version and set each plugin's version under
   `editors/` to match, because a plugin carries the server's version
   (REQ-9965). Open the change as a pull request, so CI runs the full
   test verb on it. A failing check blocks the release commit.
5. Merge the release PR onto `main` (`chore: release v<version>`).
   Preparation needs a passed run of `ci.yml` on that exact commit in
   which the Rust jobs ran. The merge queue's run counts. Start `ci.yml`
   by hand on `main` when that run skipped them.
6. Run **Release 1: Prepare** (`.github/workflows/release-prepare.yml`)
   manually on that commit of `main` before creating any tag. It builds
   debug binaries only (no optimization), validates versions, changelog
   notes, the closed milestone, and CI status, packages all archives,
   Linux packages, and VSIX files through the shared packaging workflow
   (`.github/workflows/release-package.yml`), and runs the local
   installers, Linux package lifecycle checks, and acceptance tests
   without publishing. If a job fails from a transient disturbance,
   re-run the failed job alone; after a fix, re-run preparation on the
   new `main` commit.
7. Once preparation passes on that exact commit, sign a tag named
   `v<version>` with its full SemVer version (`REQ-9960`). The one tag
   releases the server and every plugin, and each plugin reads the
   grammars in `grammars/` at its own commit, so nothing else is tagged
   first.
8. Push the tag. `.github/workflows/release.yml` first verifies the
   signed tag and checks for a passing `release-prepare.yml` run on that
   exact `main` commit, stopping before any build if none exists. It
   then builds the optimized binaries, signs, packages through
   `release-package.yml`, attests, verifies the final files, and
   publishes the GitHub release (plus optional user guide and `coc-vlie`
   npm publishing). Read its warnings: an unsigned platform says so
   there. A failed release job can be re-run without rebuilding targets
   that passed. A manual run of `release.yml` is no longer a step of a
   release; it stays available for testing changes to the optimized
   build itself and publishes nothing. Each plugin's release job
   publishes that plugin from the same tag. No other plugin has a
   release job yet; each plugin's release automation is tracked in its
   own GitHub issue.

[rustdoc-book]:
  https://doc.rust-lang.org/rustdoc/how-to-write-documentation.html
