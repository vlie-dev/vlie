// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Shared gold rendering, fixture headers, strict type record
//! comparison, and reference compiler environment.
//!
//! [`GoldWriter`] loads a fixture into a test database and renders its gold.
//! A diagnostics gold holds only the source and the diagnostics (REQ-9406):
//!
//! ```text
//! ## Source
//! [full fixture source]
//!
//! ## Diagnostics
//!   (count: N)
//! [one row per diagnostic, its range as line:column..line:column]
//! ```
//!
//! A layer dump renders through [`layer::layer_trials`], the one entry point
//! every tree under `tests/layers/<layer>/<lang>/` runs through (REQ-9421).
//! The stage builders below still assemble the full-pipeline gold of the
//! `tests/pipeline/` tree and the project golds:
//!
//! ```text
//! ## Lexer            ← from .lex_parse()
//! ## CST              ← from .lex_parse()
//! ## HIR (fn)         ← from .hir()
//! ## Scopes (fn)      ← from .hir()
//! ## Inference: fn    ← from .infer()
//! ## FileImportMap    ← from .import_map()
//! ## Resolution       ← from .resolution()
//! ## VisibleNames (Value) ← from .visible_names()
//! ## VisibleNames (Type)  ← from .visible_names()
//! ```
//!
//! # Testing
//!
//! | Invariant | Category (REQ-9420) | Requirement | Test |
//! | :-- | :-- | :-- | :-- |
//! | Command golds preserve exit codes and stream expectations for each invocation | configuration, project-model or command-line parsing | REQ-0729 | `tests/commands/exit_codes/` |
//! | Command stream checks reject incorrect text, line counts, diagnostic codes and versions | configuration, project-model or command-line parsing | — | `command::tests::output_expectations_reject_mismatches` |
//! | JSON and complete-line expectations reject missing or incorrect members | a pure data structure or algorithm | — | `command::tests::structured_stream_expectations_check_members_and_exact_lines` |
//! | Empty JSON arrays require an empty actual array | a pure data structure or algorithm | — | `command::tests::empty_json_arrays_require_empty_results` |
//! | Every member of a nonempty JSON array has the specified string fields | a pure data structure or algorithm | — | `command::tests::json_array_string_fields_require_every_member` |
//! | Extended text and JSON field observations reject changed values, counts and references | a pure data structure or algorithm | — | `command::tests::extended_stream_expectations_reject_changed_observations` |
//! | Mixed text streams verify structured records and reject malformed record lines | a pure data structure or algorithm | — | `command::tests::mixed_json_records_keep_structured_checks_among_text_lines` |
//! | JSON line checks preserve order, count and membership | a pure data structure or algorithm | — | `command::tests::json_line_expectations_check_order_count_and_members` |
//! | File checks enforce presence, text and TOML field expectations | a port contract or isolated crate boundary | — | `command::tests::file_expectations_check_presence_content_and_toml_fields` |
//! | Sandbox tree snapshots detect content and directory changes | a port contract or isolated crate boundary | — | `command::tests::sandbox_snapshots_distinguish_file_and_directory_changes` |
//! | Fixture selection rejects duplicates, unknown paths and invalid relative paths | an error path that no source file can reach | — | `command::tests::fixture_discovery_rejects_unknown_and_duplicate_selections` |
//! | Fixture paths refuse symlinks out of the sandbox | an error path that no source file can reach | — | `command::tests::fixture_paths_cannot_follow_links_outside_the_sandbox` |
//! | Command fixtures isolate daemon variables and expand native paths in environment and result strings | a port contract or isolated crate boundary | — | `command::tests::command_environment_isolates_daemon_settings_and_expands_fixture_values` |
//! | Forbidden file text is rejected in each of the isolated trees | an error path that no source file can reach | — | `command::tests::file_exclusions_scan_every_sandbox_tree` |
//! | Lexer dump printer renders aligned, lossless token rows and lexical diagnostics. | a pure data structure or algorithm | REQ-8931 | `tests/layers/lexer/` |
//! | CST dump printer renders full and diet parse trees and parser diagnostics. | a pure data structure or algorithm | REQ-9407 | `tests/layers/cst/` |
//! | Item-tree layer trials render per-file `ItemTree` dumps through `layer_trials`. | a pure data structure or algorithm | REQ-9407 | `tests/layers/items/` |
//! | HIR and scope dump printers render every lowered function body and its scope tree. | a pure data structure or algorithm | REQ-9407 | `tests/layers/items/` |
//! | Resolution dump printers render import maps, path and field resolutions, visible names, and Kotlin type aliases. | a pure data structure or algorithm | REQ-9407 | `tests/layers/resolve/` |
//! | Type-inference dump printer renders expression types and validates compiler type-record snapshots. | a pure data structure or algorithm | REQ-9407 | `tests/layers/types/` |
//! | Flow layer trials render control-flow skeletons and CFG dumps through `layer_trials`. | a pure data structure or algorithm | REQ-9407 | `tests/layers/flow/` |
//! | Semantic layer trials render semantic dumps through `layer_trials`. | a pure data structure or algorithm | REQ-9407 | `tests/layers/semantic/` |
//! | Lexer snapshots render aligned `KIND  LEN  "text"` rows and preserve every source byte in one call. | a pure data structure or algorithm | REQ-8931 | `tests/it/module_path_and_layers.rs::lexer_section_renders_aligned_rows_and_preserves_lossless_source` |
//! | A module-path JAR built under another JDK home or updated `release` file is not reused. | configuration, project-model or command-line parsing | — | `tests/it/module_path_and_layers.rs::a_jar_built_by_another_jdk_is_not_reused` |
//! | Explicit older javac releases supply the platform image and the fixture archive compiler. | configuration, project-model or command-line parsing | — | `tests/it/writer_and_decoding.rs::explicitly_pinned_compiler_supplies_the_platform_and_fixture_archives` |
//! | Fixture decoding honors UTF-8 BOM, last `-encoding`, non-UTF-8 bytes, and `read_fixture` errors. | configuration, project-model or command-line parsing | — | `tests/it/writer_and_decoding.rs::decode_fixture_and_read_fixture_cover_utf8_bom_last_encoding_and_errors` |
//! | Diagnostic `LineCol` clamps past EOF and mid-UTF-8 boundaries and formats reported/related rows. | a pure data structure or algorithm | REQ-9406 | `tests/it/annotations_and_diag.rs::diag_line_col_clamps_past_end_and_mid_utf8_character_and_respects_first_line` |
//! | Caret annotations and diagnostic positions count columns identically across tabs, non-BMP characters, and CRLF. | a pure data structure or algorithm | REQ-9406 | `tests/it/annotations_and_diag.rs::caret_annotations_and_diagnostics_count_columns_identically_across_tabs_non_bmp_and_crlf` |
//! | Each recorded error needs a Vlie error of its own codes on its line. | a pure data structure or algorithm | REQ-9424 | `tests/it/agreement.rs::each_recorded_error_of_a_shared_key_is_checked_on_its_own` |
//! | A missed or extra error line disagrees. | a pure data structure or algorithm | REQ-9424 | `tests/it/agreement.rs::a_rejected_fixture_fails_on_a_missed_or_extra_error_line` |
//! | Rejected options leave Vlie's errors in the files uncompared, and no others. | a pure data structure or algorithm | REQ-9424 | `tests/it/agreement.rs::rejected_options_say_nothing_of_the_files` |
//! | A withheld key is recorded with its requirement, and another still fails. | a pure data structure or algorithm | REQ-5351 | `tests/it/agreement.rs::a_withheld_key_is_recorded_and_another_still_fails` |
//! | Reachability is withheld in a body with a recovery node, and in no other. | a pure data structure or algorithm | REQ-5351 | `tests/it/agreement.rs::reachability_is_withheld_only_in_the_body_with_a_recovery_node` |
//! | An error that follows from a missing operand is withheld, and one at a whole construct isn't. | a pure data structure or algorithm | REQ-5351 | `tests/it/agreement.rs::an_error_at_a_construct_without_its_operand_is_withheld` |
//! | A diagnostic over two lines answers the recorded errors of one of them. | a pure data structure or algorithm | REQ-9424 | `tests/it/agreement.rs::a_diagnostic_answers_one_line` |
//! | An error at a reported name is withheld. | a pure data structure or algorithm | REQ-5351 | `tests/it/agreement.rs::an_error_at_a_reported_name_is_withheld` |
//! | An error of a descriptor is withheld only without its module declaration. | a pure data structure or algorithm | REQ-5351 | `tests/it/agreement.rs::an_error_of_a_descriptor_is_withheld_only_without_its_module` |
//! | A check of a type that isn't resolved is withheld. | a pure data structure or algorithm | REQ-5351 | `tests/it/agreement.rs::a_check_of_an_unresolved_type_is_withheld` |
//! | A module-dependent error is withheld when a module it compares is unknown. | a pure data structure or algorithm | REQ-5351 | `tests/it/agreement.rs::a_module_dependent_error_is_withheld_when_a_module_is_unknown` |
//! | An unresolved name is withheld under an incomplete class path. | a pure data structure or algorithm | REQ-5351 | `tests/it/agreement.rs::an_unresolved_name_is_withheld_under_an_incomplete_class_path` |
//! | An error in a file Vlie doesn't analyze is withheld by no requirement. | a pure data structure or algorithm | REQ-5351 | `tests/it/agreement.rs::an_error_outside_the_analyzed_files_is_not_withheld` |
//! | An illegal character is withheld where its bytes are undecodable. | a pure data structure or algorithm | REQ-5351 | `tests/it/agreement.rs::an_illegal_character_is_withheld_where_it_is_undecodable` |
//! | A key outside the comparison disagrees with nothing. | a pure data structure or algorithm | REQ-9428 | `tests/it/agreement.rs::a_key_outside_the_comparison_disagrees_with_nothing` |
//! | A recorded key no descriptor maps is named. | a pure data structure or algorithm | REQ-9428 | `tests/it/agreement.rs::an_unmapped_recorded_key_is_named_whatever_its_level` |
//! | An update writes no gold for a fixture that breaks a rule of its own, and writes clean updates under `UPDATE_EXPECT=1`. | an error path that no source file can reach | REQ-9405 | `tests/it/layer_and_worker.rs::an_update_writes_no_gold_for_a_fixture_with_a_problem` |
//! | Only a gold that holds the rendered text to the byte passes. | an error path that no source file can reach | REQ-9406 | `tests/it/layer_and_worker.rs::a_missing_empty_or_malformed_gold_fails` |
//! | A header key without a value fails. | configuration, project-model or command-line parsing | — | `tests/it/header.rs::a_key_that_states_nothing_is_rejected` |
//! | A repeated single-valued header key fails. | configuration, project-model or command-line parsing | — | `tests/it/header.rs::a_repeated_single_valued_key_is_rejected` |
//! | A processor header names a loaded bundled extension. | configuration, project-model or command-line parsing | — | `tests/it/header.rs::processor_header_names_a_loaded_bundled_extension` |
//! | A panic fails its trial with its message and place, and a gold mismatch is named as one. | an error path that no source file can reach | REQ-9431 | `tests/it/layer_and_worker.rs::a_panic_is_reported_with_its_message_and_place` |
//! | A timed-out fixture fails its trial and spawns a fresh worker so the next trial cannot be blocked. | concurrency or cancellation | REQ-9431 | `tests/it/layer_and_worker.rs::a_timed_out_fixture_cannot_block_the_next_trial` |
//! | Strict compiler type-record comparison rejects missing, stale, legacy, and differing snapshots. | a pure data structure or algorithm | REQ-9423 | `tests/it/type_records.rs::type_records_fail_on_a_type_only_difference` |

#[cfg(test)]
use vlie_test_support as _;

pub mod agreement;
pub mod annotations;
pub mod command;
mod config;
pub mod diag;
pub mod header;
pub mod hir;
pub mod infer;
pub mod layer;
pub mod lex_parse;
pub mod module_path;
pub mod resolve;
mod test_modules;
/// Reference compiler type records in fixtures.
pub mod type_records;
mod unwind;
mod withheld;
mod worker;

use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::OnceLock;

use rowan::TokenAtOffset;
use vlie_core::{FileId, Language, TargetVersions};
use vlie_diagnostics::Diagnostic;
use vlie_fixtures::{FixtureFile, split_multi_file_fixture};
use vlie_salsa::{SourceFile, TestDb};

pub use agreement::{Agreement, LocatedDiagnostic, compare_with_verdict};
pub use annotations::{AnnotationError, Expectation};
pub use diag::{FileText, LineCol};
pub use header::{FixtureHeader, HeaderError};
pub use worker::{fixture_trial, fixture_trial_with_limit};

/// A fixture's text, decoded from its bytes as Vlie reads a source file, and
/// the byte sequences its encoding couldn't map.
pub struct DecodedFixture {
    /// The text, with U+FFFD for each sequence.
    pub text: String,
    /// The sequences, `None` when there is none.
    pub undecodable: Option<std::sync::Arc<vlie_core::Undecodable>>,
}

/// Decode a fixture's bytes with the encoding its `options:` header's last
/// `-encoding` names, as the VFS decodes a file of a module that passes it,
/// so a fixture can hold a byte its encoding can't map (ADR-0546).
///
/// A fixture that is UTF-8 and states no other encoding is its text as it
/// stands, with no binary detection and no byte order mark stripped.
pub fn decode_fixture(bytes: &[u8]) -> DecodedFixture {
    let encoding = fixture_encoding(bytes);
    let utf8 = encoding
        .as_deref()
        .is_none_or(|name| vlie_core::java_charset(name) == Some("UTF-8"));
    if utf8 && let Ok(text) = std::str::from_utf8(bytes) {
        return DecodedFixture {
            text: text.to_string(),
            undecodable: None,
        };
    }
    let decoded = vlie_vfs::SourceEncoding::javac(encoding.as_deref()).decode(bytes);
    DecodedFixture {
        text: decoded.text,
        undecodable: decoded.undecodable,
    }
}

/// The text of the fixture at `path`, decoded as [`decode_fixture`] decodes
/// it, for a reader of its header and annotations.
pub fn read_fixture(path: &std::path::Path) -> std::io::Result<String> {
    Ok(decode_fixture(&std::fs::read(path)?).text)
}

/// The value of the last `-encoding` the header's `options:` lines pass.
fn fixture_encoding(bytes: &[u8]) -> Option<String> {
    let split = vlie_fixtures::FixtureHeaderSplit::parse(bytes);
    let words: Vec<&str> = split
        .lines
        .iter()
        .filter_map(|(text, _)| text.as_deref())
        .filter_map(vlie_fixtures::fixture_header_line)
        .filter(|(key, _)| *key == "options")
        .flat_map(|(_, value)| value.split_whitespace())
        .collect();
    words
        .windows(2)
        .rev()
        .find(|pair| pair[0] == "-encoding")
        .map(|pair| pair[1].to_string())
}

pub use vlie_binary_archives::jdk_jar_entry;

/// The detected Kotlin standard-library JAR, resolved once per process.
///
/// Wired onto the Salsa classpath alongside the JDK so `kotlin.*` types resolve
/// from the **real** `kotlin-stdlib.jar` bytecode — including the Kotlin
/// `@Metadata` that carries nullability, variance, and member signatures — rather
/// than from hand-written stubs. `None` when no stdlib is installed, in which case
/// Kotlin fixtures fall back to whatever local declarations they provide.
fn kotlin_stdlib_jar_entry() -> Option<&'static vlie_salsa::JarEntry> {
    static STDLIB: OnceLock<Option<vlie_salsa::JarEntry>> = OnceLock::new();
    STDLIB
        .get_or_init(|| {
            let path = vlie_binary_archives::detect_kotlin_stdlib()?;
            // A regular JAR: fingerprint it the same cheap way as the JDK image
            // (byte length + mtime) so distinct stdlib versions get distinct
            // disk-cache entries while a single version's cache is shared.
            let fingerprint = vlie_binary_archives::archive_version_fingerprint(&path);
            Some(vlie_salsa::JarEntry::new(path, fingerprint))
        })
        .as_ref()
}

/// A fixture with a javac verdict uses that compiler's platform classes
/// and builds fixture archives with the same JDK, which this gives with its
/// feature version. Fixtures without a javac verdict use the normally
/// detected JDK.
fn verdict_jdk(
    header: &FixtureHeader,
) -> Result<Option<(vlie_core::JavaVersion, PathBuf)>, HeaderError> {
    let Some(verdict) = header.verdict.as_ref().filter(|v| v.compiler == "javac") else {
        return Ok(None);
    };
    let error = |message| HeaderError { line: 1, message };
    let version = &verdict.version;
    let feature = version
        .split('.')
        .next()
        .and_then(|v| v.parse::<u8>().ok())
        .ok_or_else(|| {
            error(format!(
                "a javac verdict names a version such as 27.0.1, found {version:?}"
            ))
        })?;
    let home = reference_jdk_home(version, feature).ok_or_else(|| {
        error(format!(
            "fixture requires javac {version}; set VLIE_TEST_JDK_{feature} to that JDK's home"
        ))
    })?;
    Ok(Some((vlie_core::JavaVersion(feature), home)))
}

/// What each key resolves to, once per process.
type ResolvedOnce<K, V> = parking_lot::Mutex<BTreeMap<K, Arc<OnceLock<Option<V>>>>>;

/// What `key` resolves to. Only a trial that asks for the same key waits while
/// `resolve` searches the disk.
fn resolve_once<K: Ord, V: Clone>(
    resolved: &ResolvedOnce<K, V>,
    key: K,
    resolve: impl FnOnce() -> Option<V>,
) -> Option<V> {
    let slot = Arc::clone(resolved.lock().entry(key).or_default());
    slot.get_or_init(resolve).clone()
}

/// The exact javac version installed on the host. A release fixture can be
/// run without changing the process-wide JAVA_HOME (including parallel gold
/// runs for different compiler releases).
fn reference_jdk_home(version: &str, feature: u8) -> Option<PathBuf> {
    static HOMES: ResolvedOnce<String, PathBuf> = parking_lot::Mutex::new(BTreeMap::new());
    resolve_once(&HOMES, version.to_owned(), || {
        find_reference_jdk(version, feature)
    })
}

/// The home of an installed JDK whose javac is `version`: the one
/// `VLIE_TEST_JDK_<feature>` names, the detected one, the one in the user's
/// cache, or one below a place where JDKs are installed.
fn find_reference_jdk(version: &str, feature: u8) -> Option<PathBuf> {
    let matches = |home: &std::path::Path| {
        let Ok(release) = std::fs::read_to_string(home.join("release")) else {
            return false;
        };
        release.lines().any(|line| {
            line.strip_prefix("JAVA_VERSION=")
                .is_some_and(|value| value.trim_matches('"') == version)
        }) && vlie_binary_archives::jdk_at(home).is_known()
            && home
                .join("bin")
                .join(format!("javac{}", std::env::consts::EXE_SUFFIX))
                .is_file()
    };
    let explicit = std::env::var_os(format!("VLIE_TEST_JDK_{feature}")).map(PathBuf::from);
    let cached = vlie_core::user_cache_dir().join("jdk").join(version);
    let detected = module_path::jdk_home();
    let candidates = [explicit, detected, Some(cached)];
    if let Some(home) = candidates.into_iter().flatten().find(|home| matches(home)) {
        return Some(home);
    }
    let mut roots = vlie_runtime::jdk::system_install_roots(
        &vlie_runtime::jdk::unix_install_roots(),
        &vlie_runtime::jdk::program_files(),
    );
    let user_home = std::env::var_os("HOME").map(PathBuf::from);
    let mise = std::env::var_os("MISE_DATA_DIR")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("XDG_DATA_HOME").map(|dir| PathBuf::from(dir).join("mise")))
        .or_else(|| user_home.as_ref().map(|dir| dir.join(".local/share/mise")));
    if let Some(mise) = mise {
        roots.push(mise.join("installs/java"));
    }
    if let Some(home) = user_home {
        roots.push(home.join(".sdkman/candidates/java"));
    }
    roots
        .into_iter()
        .flat_map(|root| {
            let entries = std::fs::read_dir(&root)
                .into_iter()
                .flatten()
                .filter_map(Result::ok)
                .map(|entry| entry.path());
            std::iter::once(root).chain(entries)
        })
        .flat_map(|entry| vlie_runtime::jdk::home_candidates(&entry))
        .find(|home| matches(home))
}

/// The JDK as `javac --release <release>` reads it, from its `lib/ct.sym`,
/// resolved once per runtime image and release per process. `None` when
/// that JDK can't serve the release.
fn jdk_release_entry(image: &vlie_salsa::JarEntry, release: u16) -> Option<vlie_salsa::JarEntry> {
    static VIEWS: ResolvedOnce<(PathBuf, u16), vlie_salsa::JarEntry> =
        parking_lot::Mutex::new(BTreeMap::new());
    resolve_once(&VIEWS, (image.path.clone(), release), || {
        let ct_sym = vlie_library_index::jdk_release_view(&image.path, release)?;
        let fingerprint = vlie_binary_archives::archive_version_fingerprint(&ct_sym);
        Some(vlie_salsa::JarEntry::at_release(
            ct_sym,
            fingerprint,
            release,
        ))
    })
}

/// Set the JDK and Kotlin stdlib as the database classpath.
///
/// Both are optional: whichever is present is included. This mirrors how a real
/// project sees the JDK plus its Kotlin dependency, so gold fixtures resolve
/// `java.*` and `kotlin.*` from real bytecode. A fixture of Java files alone
/// reads the JDK at `java_release`, as the oracle's `javac --release` does,
/// and falls back to the runtime image when the JDK can't serve it; one with a
/// Kotlin file reads the image, as kotlinc does. The JARs the fixture's
/// `modulepath/` and `classpath/` files compile into, `archives`, follow
/// them.
fn set_jdk_classpath(
    db: &mut TestDb,
    java_release: Option<u16>,
    jdk_home: Option<&std::path::Path>,
    archives: &[vlie_salsa::JarEntry],
) {
    use vlie_salsa::Db as _;

    // The library cache opens outside every query, as the bootstrap opens
    // it, and stays leased on the database while the fixture's queries run.
    let library_cache = vlie_library_index::open_stub_cache();
    db.db_mut()
        .set_library_cache_lease(library_cache.map(|lease| {
            std::sync::Arc::new(lease) as std::sync::Arc<dyn std::any::Any + Send + Sync>
        }));
    let image = if let Some(home) = jdk_home {
        let source = vlie_binary_archives::jdk_at(home);
        source.path().map(|path| {
            vlie_salsa::JarEntry::new(
                path.to_path_buf(),
                vlie_binary_archives::archive_version_fingerprint(path),
            )
        })
    } else {
        jdk_jar_entry().cloned()
    };
    let jdk = image.map(|image| {
        java_release
            .and_then(|release| jdk_release_entry(&image, release))
            .unwrap_or(image)
    });
    let entries: Vec<vlie_salsa::JarEntry> = [jdk, kotlin_stdlib_jar_entry().cloned()]
        .into_iter()
        .flatten()
        .chain(archives.iter().cloned())
        .collect();
    if entries.is_empty() {
        return;
    }
    let jars: std::sync::Arc<[vlie_salsa::JarEntry]> = std::sync::Arc::from(entries.as_slice());
    let inner = db.db_mut();
    let classpath = vlie_salsa::ClasspathInput::new(inner, jars);
    inner.set_classpath(classpath);
}

/// Reports why the files a fixture embeds have no one meaning: two have one
/// name, of which the verdict command's directory holds the last alone, two of
/// one build module state different dependencies, of which it compiles with the
/// first, or one states a dependency that is no build module of the fixture,
/// so the edge it means is lost.
fn check_embedded_files(files: &[FixtureFile]) -> Result<(), String> {
    let mut names = BTreeSet::new();
    let mut dependencies: BTreeMap<&str, &[String]> = BTreeMap::new();
    for file in files {
        if let Some(name) = file.name.as_deref()
            && !names.insert(name)
        {
            return Err(format!("the fixture embeds the file {name:?} twice"));
        }
        if let (Some(module), Some(deps)) = (&file.module_id, &file.module_deps)
            && *dependencies.entry(module).or_insert(deps) != deps.as_slice()
        {
            return Err(format!(
                "the files of build module {module:?} state different dependencies"
            ));
        }
    }
    let modules: BTreeSet<&str> = files
        .iter()
        .filter_map(|file| file.module_id.as_deref())
        .collect();
    for (module, deps) in dependencies {
        for dep in deps {
            let name = ["friend:", "refines:"]
                .iter()
                .find_map(|kind| dep.strip_prefix(kind))
                .unwrap_or(dep);
            if !modules.contains(name) {
                return Err(format!(
                    "build module {module:?} depends on {dep:?}, which no file belongs to; write \
                     `// MODULE: <id> -> <dep>, friend:<dep>, refines:<dep>`"
                ));
            }
        }
    }
    Ok(())
}

/// The fixture's project files as configuration files, each with the paths
/// its import lines name among the others, relative to its directory, as
/// the bootstrap reads them from a project (ADR-0687, ADR-0688).
fn project_config_files(
    files: &[FixtureFile],
) -> Result<Vec<vlie_salsa::ExtensionConfigFile>, HeaderError> {
    use vlie_salsa::ExtensionHost;

    let host = config::bundled_host().map_err(|message| HeaderError {
        line: 1,
        message: message.to_owned(),
    })?;
    let keywords: Vec<&str> = host
        .extensions()
        .iter()
        .filter_map(|e| e.config_import.as_deref())
        .collect();
    Ok(files
        .iter()
        .filter_map(|f| {
            let name = f.name.as_deref()?;
            let (dir, file_name) = name.rsplit_once('/').unwrap_or(("", name));
            let imports = f
                .content
                .lines()
                .filter_map(|line| {
                    let line = line.trim();
                    let target = keywords.iter().find_map(|k| {
                        line.strip_prefix(*k)
                            .filter(|rest| rest.starts_with([' ', '\t']))
                    })?;
                    joined_path(dir, target.trim())
                })
                .collect();
            Some(vlie_salsa::ExtensionConfigFile {
                dir: dir.into(),
                name: file_name.into(),
                text: std::sync::Arc::from(f.content.as_str()),
                imports,
            })
        })
        .collect())
}

/// `relative` taken from the fixture directory `dir`, `..` and `.`
/// resolved, or `None` when it leaves the fixture's root.
fn joined_path(dir: &str, relative: &str) -> Option<smol_str::SmolStr> {
    let mut parts: Vec<&str> = dir.split('/').filter(|s| !s.is_empty()).collect();
    for segment in relative.split('/') {
        match segment {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            s => parts.push(s),
        }
    }
    Some(parts.join("/").into())
}

/// The source path `module-options:` gives the compilation of a build module
/// in place of the fixture's `sourcepath/`, as logical paths.
fn own_source_paths(
    header: &FixtureHeader,
) -> BTreeMap<vlie_salsa::CompilationId, Option<Vec<smol_str::SmolStr>>> {
    header
        .module_options
        .iter()
        .filter_map(|(module, words)| {
            let entries = vlie_salsa::JavacOptions::parse(words).source_path?;
            let entries = entries
                .iter()
                .map(|entry| smol_str::SmolStr::new(entry.to_string_lossy()))
                .collect();
            let id = vlie_salsa::CompilationId {
                module: module.into(),
                name: "main".into(),
            };
            Some((id, Some(entries)))
        })
        .collect()
}

/// The first-level directories of a fixture that hold a `module-info.java`.
fn descriptor_dirs(files: &[FixtureFile]) -> Vec<&str> {
    files
        .iter()
        .filter_map(|f| f.name.as_deref())
        .filter(|n| n.ends_with("/module-info.java"))
        .filter_map(|n| n.split('/').next())
        .collect()
}

/// Whether `cargo xtask verdict` compiles the fixture with its root as the
/// module source path: it has a `module-info.java` below a directory and
/// its header doesn't state `module-source-path: none`.
fn compiles_with_module_source_path(files: &[FixtureFile], header: &FixtureHeader) -> bool {
    !header.no_module_source_path && !descriptor_dirs(files).is_empty()
}

/// Where javac's module system places each embedded file, as `cargo xtask
/// verdict` compiles the fixture: a fixture with a `module-info.java` below
/// a directory compiles with the fixture's root as its module source path,
/// so a file under a first-level directory that holds a `module-info.java`
/// lies in the directory of the module that directory names. A build module
/// the verdict patches into a dependency's module, whose descriptor names
/// the module a dependency declares, and a fixture whose header states
/// `module-source-path: none`, compile with no module source path, and
/// place no file.
fn module_source_path_placements(
    files: &[FixtureFile],
    file_ids: &[FileId],
    header: &FixtureHeader,
) -> BTreeMap<FileId, vlie_salsa::ModulePlacement> {
    let mut placements = BTreeMap::new();
    if !compiles_with_module_source_path(files, header) {
        return placements;
    }
    let descriptor_dirs = descriptor_dirs(files);
    let declared = |id: &str| vlie_fixtures::declared_module(files, id);
    let patched = |file: &FixtureFile| {
        let (Some(id), Some(deps)) = (file.module_id.as_deref(), file.module_deps.as_ref()) else {
            return false;
        };
        declared(id).is_some_and(|name| deps.iter().any(|d| declared(d) == Some(name)))
    };
    for (file, &id) in files.iter().zip(file_ids) {
        let Some((dir, _)) = file.name.as_deref().and_then(|n| n.split_once('/')) else {
            continue;
        };
        if descriptor_dirs.contains(&dir) && !patched(file) {
            placements.insert(
                id,
                vlie_salsa::ModulePlacement::SourcePath {
                    name: smol_str::SmolStr::new(dir),
                    root: smol_str::SmolStr::new(dir),
                },
            );
        }
    }
    placements
}

/// A diagnostic paired with the index of the embedded file its range indexes.
struct GoldDiag {
    diag: Diagnostic,
    file: usize,
}

/// Builder for gold test output.
///
/// # Usage
///
/// ```ignore
/// let output = vlie_gold::GoldWriter::new(&source, "Point.java", Language::Java)
///     .lex_parse()
///     .hir()
///     .finish();
/// expect_test::expect_file![gold_path].assert_eq(&output);
/// ```
pub struct GoldWriter {
    /// Full combined fixture source (all files + marker lines).
    source: String,
    /// Individual embedded files split from `source`.
    files: Vec<FixtureFile>,
    /// The database handle of each embedded file, in the order of `files`.
    source_files: Vec<SourceFile>,
    /// The file id of each embedded file, in the order of `files`.
    file_ids: Vec<FileId>,
    /// The fixture's `//!` header.
    header: FixtureHeader,
    db: TestDb,
    /// Accumulated diagnostics from all stages, each paired with its file.
    diags: Vec<GoldDiag>,
    /// Formatted section strings accumulated across stages (each starts with `\n## …\n`).
    sections: Vec<String>,
}

impl GoldWriter {
    /// Create a new `GoldWriter` from fixture source text.
    ///
    /// # Panics
    ///
    /// Panics when the fixture's `//!` header is malformed; see
    /// [`GoldWriter::try_new`] for a caller that reports it instead.
    pub fn new(source: &str, fixture_name: &str, default_lang: Language) -> Self {
        Self::try_new(source, fixture_name, default_lang).unwrap_or_else(|e| panic!("{e}"))
    }

    /// Create a new `GoldWriter` from fixture source text, or report a
    /// malformed `//!` header.
    ///
    /// Parses the header, splits on `// ===== file: <name> =====` markers,
    /// loads every embedded file into a fresh `TestDb`, applies the header's
    /// `release:` and `language-version:` levels, and seals the workspace.
    ///
    /// `fixture_name` is the fixture's file name, such as `Point.java`. A
    /// file without a marker takes it, because `cargo xtask verdict` compiles
    /// that file under the same name, and the name decides which top-level
    /// type may be public (JLS 7.6) and names a compact source file's class.
    pub fn try_new(
        source: &str,
        fixture_name: &str,
        default_lang: Language,
    ) -> Result<Self, HeaderError> {
        let header = FixtureHeader::parse(source)?;
        // Only a javac verdict identifies the Java compiler and its implicit
        // source level. Mixed fixtures can instead record kotlinc's version.
        let verdict_jdk = verdict_jdk(&header)?;
        let javac_version = verdict_jdk.as_ref().map(|(version, _)| *version);
        let selected_jdk = verdict_jdk.as_ref().map(|(_, home)| home.as_path());
        // CST mode metadata is separate from the program under test: a
        // fixture can exercise an empty file or an exact byte offset.
        let body = if header.cst.is_some() {
            let offset = source
                .split_inclusive('\n')
                .take(header.line_count)
                .map(str::len)
                .sum::<usize>();
            &source[offset..]
        } else {
            source
        };
        let mut embedded = split_multi_file_fixture(body, default_lang);
        check_embedded_files(&embedded).map_err(|message| HeaderError { line: 1, message })?;
        if header.cst.is_some() {
            for file in &mut embedded {
                file.first_line += header.line_count;
            }
        }
        // A file under `modulepath/<jar>/` compiles into a JAR on the module
        // path, not into the fixture's own compilation.
        // A file under `classpath/<jar>/` compiles into a JAR on the class
        // path alone, and one under `patcharchive/<module>/` into a JAR the
        // compilation patches into that module.
        let (archive_files, files): (Vec<FixtureFile>, Vec<FixtureFile>) =
            embedded.into_iter().partition(FixtureFile::in_archive);
        let (class_files, files): (Vec<FixtureFile>, Vec<FixtureFile>) =
            files.into_iter().partition(module_path::is_class_file);
        let (jars, files): (Vec<FixtureFile>, Vec<FixtureFile>) =
            files.into_iter().partition(|f| f.prebuilt_jar().is_some());
        let (source_path_files, files): (Vec<FixtureFile>, Vec<FixtureFile>) =
            files.into_iter().partition(FixtureFile::on_source_path);
        let (project_files, files): (Vec<FixtureFile>, Vec<FixtureFile>) =
            files.into_iter().partition(FixtureFile::is_project_file);
        test_modules::check(
            &header,
            &files,
            !vlie_fixtures::patch_archives(&archive_files).is_empty(),
        )
        .map_err(|message| HeaderError { line: 1, message })?;
        let module_path = module_path::build_jars_with_jdk(&archive_files, selected_jdk)
            .map_err(|message| HeaderError { line: 1, message })?;
        let mut class_path =
            module_path::build_class_path_jars_with_jdk(&archive_files, selected_jdk)
                .map_err(|message| HeaderError { line: 1, message })?;
        let patch_archives =
            module_path::build_patch_archives_with_jdk(&archive_files, selected_jdk)
                .map_err(|message| HeaderError { line: 1, message })?;
        let class_files = module_path::class_directory(&class_files)
            .map_err(|message| HeaderError { line: 1, message })?;
        class_path.extend(
            module_path::prebuilt_jars(&jars)
                .map_err(|message| HeaderError { line: 1, message })?,
        );
        let mut db = TestDb::new();
        if !project_files.is_empty() {
            let config = project_config_files(&project_files)?;
            // ADR-0688: each project file is also one an import line can
            // name.
            let imported: std::sync::Arc<[vlie_salsa::ExtensionConfigFile]> =
                std::sync::Arc::from(&config[..]);
            let input = vlie_salsa::ExtensionConfigFiles::new(
                db.db(),
                "".into(),
                std::sync::Arc::from(config),
                imported,
            );
            db.db_mut().set_extension_config_files(input);
        }
        let mut source_files = Vec::with_capacity(files.len());
        let mut file_ids = Vec::with_capacity(files.len());
        let mut module_assignments = BTreeMap::new();
        let mut module_dependencies: BTreeMap<smol_str::SmolStr, Vec<smol_str::SmolStr>> =
            BTreeMap::new();
        for file in &files {
            if !matches!(
                file.language,
                Language::Java | Language::Kotlin | Language::KotlinScript
            ) {
                panic!("unsupported language for gold fixture: {:?}", file.language);
            }
            // Use the marker filename as the file's logical path so source-root /
            // module attribution (e.g. `a/module-info.java` → module root `a`)
            // works in multi-file fixtures. A file without a marker is the
            // fixture itself.
            let path = file
                .name
                .clone()
                .unwrap_or_else(|| format!("src/{fixture_name}"));
            let (sf, file_id) = db.add_file_at(&path, &file.content, file.language);
            if let Some(module_id) = &file.module_id {
                module_assignments.insert(file_id, smol_str::SmolStr::new(module_id));
                if let Some(deps) = &file.module_deps {
                    module_dependencies.insert(
                        smol_str::SmolStr::new(module_id),
                        deps.iter().map(smol_str::SmolStr::new).collect(),
                    );
                }
            }
            source_files.push(sf);
            file_ids.push(file_id);
        }
        assert!(
            !source_files.is_empty(),
            "fixture must contain at least one file"
        );
        let own_source_paths = own_source_paths(&header);
        // The source path files follow every compiled file, so a compiled
        // declaration wins a name both declare, and belong to the fixture's
        // compilation's source path.
        if !source_path_files.is_empty() {
            let mut on_source_path = std::collections::BTreeSet::new();
            for file in &source_path_files {
                let path = file.name.clone().unwrap_or_default();
                let (_, file_id) = db.add_file_at(&path, &file.content, file.language);
                on_source_path.insert(file_id);
            }
            let entries = vec![smol_str::SmolStr::new(
                vlie_fixtures::SOURCE_PATH_DIR.trim_end_matches('/'),
            )];
            let by_module = files
                .iter()
                .filter_map(|f| f.module_id.as_deref())
                .map(|id| (smol_str::SmolStr::new(id), entries.clone()))
                .collect();
            let paths = vlie_salsa::SourcePaths::builder(by_module, Some(entries), on_source_path)
                .by_compilation(own_source_paths.clone())
                .new(db.db());
            vlie_salsa::Db::set_source_paths(db.db_mut(), paths);
        }
        // A `source:` fixture compiles with `-source` and no `--release`, so
        // javac reads the runtime image itself, every package of it.
        let java_only = files.iter().all(|f| f.language == Language::Java);
        let compiler = javac_version.unwrap_or(vlie_core::JavaVersion::LATEST);
        let java_release = (java_only && header.source.is_none())
            .then(|| u16::from(header.release.unwrap_or(compiler).0));
        class_path.extend(class_files);
        // A multi-release archive serves the entries javac selects (JEP
        // 238): those of `--release`, else those of the reference javac's
        // own version, with or without `source:`.
        let archive_release = u16::from(header.release.unwrap_or(compiler).0);
        let archives: Vec<vlie_salsa::JarEntry> = module_path
            .iter()
            .chain(&class_path)
            .chain(patch_archives.iter().map(|(_, jar)| jar))
            .map(|jar| {
                if vlie_binary_archives::is_multi_release_jar(&jar.path) {
                    vlie_salsa::JarEntry::at_release(jar.path.clone(), jar.hash, archive_release)
                } else {
                    jar.clone()
                }
            })
            .collect();
        set_jdk_classpath(&mut db, java_release, selected_jdk, &archives);
        if let Some(fault) = header.workspace_classpath.as_deref() {
            let inner = db.db_mut();
            let incomplete = if fault == "incomplete" {
                file_ids.iter().copied().collect()
            } else {
                Default::default()
            };
            let completeness = vlie_salsa::ClasspathCompleteness::new(inner, incomplete);
            inner.set_classpath_completeness(completeness);
            let jars = inner
                .classpath()
                .map(|cp| cp.jars(inner).to_vec())
                .unwrap_or_default();
            let jars = jars
                .into_iter()
                .filter(|jar| match fault {
                    "no-jdk" => !jar.jdk_platform,
                    "no-stdlib" => {
                        vlie_binary_archives::inspect_kotlin_stdlib(&jar.path)
                            != vlie_binary_archives::StdlibAvailability::Readable
                    }
                    _ => true,
                })
                .collect::<Vec<_>>();
            let classpath = vlie_salsa::ClasspathInput::new(inner, jars.into());
            inner.set_classpath(classpath);
        }
        // ADR-0535: the fixture compiles with its `options:` and with its
        // `modulepath/` archives on the module path, as the verdict's javac
        // does. ADR-0547: its `patchmodule/<module>/` directories are
        // patched into their modules, and a module source path puts javac
        // in its multi-module mode.
        // `source:` compiles with `-source` and `-target` at that level, as
        // the verdict's javac runs, before `options:`, so a `-target` there
        // overrides it as it does on the verdict's command line.
        let mut args = Vec::new();
        if let Some(source) = header.source {
            let level = source.0.to_string();
            args.extend([
                "-source".to_string(),
                level.clone(),
                "-target".to_string(),
                level,
            ]);
        }
        args.extend(header.options.iter().cloned());
        // `xlint:` reaches the compilation as the verdict's javac takes it:
        // a lint category as `-Xlint:<category>`, and a hidden option and
        // `-Xdoclint` as themselves, so Vlie enables the warnings from the
        // options as it does for a build's (ADR-0670, ADR-0675).
        let categories: Vec<&str> = header
            .xlint
            .iter()
            .map(String::as_str)
            .filter(|x| !x.starts_with('-'))
            .collect();
        if !categories.is_empty() {
            args.push(format!("-Xlint:{}", categories.join(",")));
        }
        args.extend(header.xlint.iter().filter(|x| x.starts_with('-')).cloned());
        args.extend(vlie_fixtures::patch_module_args(&files));
        for (module, jar) in &patch_archives {
            args.push("--patch-module".to_string());
            args.push(format!("{module}={}", jar.path.display()));
        }
        let module_source_path = compiles_with_module_source_path(&files, &header);
        let options_of = |args: &[String]| {
            let mut javac = vlie_salsa::JavacOptions::parse(args);
            javac.module_path = module_path.iter().map(|jar| jar.path.clone()).collect();
            javac.enable_preview = header.preview;
            // The verdict supplies a temporary output directory by default.
            if javac.modules_to_compile.is_some()
                && !header.no_class_output
                && javac.output_dir.is_none()
            {
                javac.output_dir = Some(std::path::PathBuf::from("out"));
            }
            if module_source_path {
                javac.module_source_path = Some(".".to_string());
            }
            // A fixture names a missing path element by an absolute path, so
            // the directory it would be read against doesn't matter.
            javac.find_missing_path_elements_with(
                std::path::Path::new("/"),
                &vlie_runtime::OsPathProbe,
            );
            javac
        };
        let javac = options_of(&args);
        // `module-options:` gives a build module's compilation options of its
        // own, after the fixture's, as the verdict's javac takes them.
        let mut by_module = BTreeMap::new();
        for (module, words) in &header.module_options {
            if !files.iter().any(|f| f.module_id.as_deref() == Some(module)) {
                return Err(HeaderError {
                    line: 1,
                    message: format!("`module-options:` names {module:?}, which no file is of"),
                });
            }
            let args: Vec<String> = args.iter().chain(words).cloned().collect();
            by_module.insert(
                smol_str::SmolStr::new(module),
                std::sync::Arc::new(options_of(&args)),
            );
        }
        for module in &header.no_stdlib_modules {
            if !files
                .iter()
                .any(|f| f.module_id.as_deref() == Some(module.as_str()))
            {
                return Err(HeaderError {
                    line: 1,
                    message: format!("`no-stdlib-modules:` names {module:?}, which no file is of"),
                });
            }
        }
        let mut placements = module_source_path_placements(&files, &file_ids, &header);
        for (file, &id) in files.iter().zip(&file_ids) {
            let Some(name) = file.name.as_deref() else {
                continue;
            };
            if let Some(module) = javac.patched_module_with(
                std::path::Path::new(name),
                "".as_ref(),
                &vlie_runtime::OsPathProbe,
            ) {
                placements.insert(
                    id,
                    vlie_salsa::ModulePlacement::Patch {
                        name: module.clone(),
                    },
                );
            }
        }
        let force_preview = javac.hidden.force_preview;
        let class_output_dir = javac.output_dir.clone();
        let module_output_dirs: BTreeMap<smol_str::SmolStr, std::path::PathBuf> = by_module
            .iter()
            .filter_map(|(module, opts)| {
                opts.output_dir
                    .as_ref()
                    .map(|dir| (module.clone(), dir.clone()))
            })
            .collect();
        let has_any_output_dir = class_output_dir.is_some() || !module_output_dirs.is_empty();
        // Pass any Kotlin compiler arguments (`-module-name=...`, `-Wextra`,
        // `-Xuse-fir-experimental-checkers`, `-Xjsr305=...`,
        // `-Xjspecify-annotations=...`, `-Xnullability-annotations=...`,
        // `-XXLanguage:...`, `-nowarn`) into the file's compilation, as a synced
        // module does.
        let mut kotlin_args = header.kotlin_args.clone();
        if let Some(version) = header.api_version {
            kotlin_args.push(format!("-api-version={version}"));
        }
        if let Some(module) = &header.kotlin_module_name {
            kotlin_args.push(format!("-module-name={module}"));
        }
        if header.options.iter().any(|o| o == "-nowarn") {
            kotlin_args.push("-nowarn".to_string());
        }
        let kotlinc = (header.kotlin_module_name.is_some()
            || vlie_core::kotlinc_extra_warnings(&kotlin_args)
            || vlie_core::kotlinc_experimental_checkers(&kotlin_args)
            || header.kotlin_compiler.is_some()
            || !kotlin_args.is_empty())
        .then(|| {
            let mut options = vlie_salsa::KotlincOptions::parse(&kotlin_args);
            options.compiler_version = header
                .kotlin_compiler
                .as_deref()
                .and_then(vlie_core::KotlinCompilerVersion::of_release);
            // A compiler applies its own language version where nothing
            // states another.
            if options.language_version.is_none() && header.language_version.is_none() {
                options.language_version = options
                    .compiler_version
                    .map(|version| version.language_version());
            }
            std::sync::Arc::new(options)
        });
        let options = vlie_salsa::CompilerOptions::new(
            db.db(),
            by_module,
            BTreeMap::new(),
            std::sync::Arc::new(javac),
            BTreeMap::new(),
            std::sync::Arc::default(),
        );
        vlie_salsa::Db::set_compiler_options(db.db_mut(), options);
        db.seal_workspace();
        let patches: std::sync::Arc<[vlie_salsa::PatchArchive]> = patch_archives
            .iter()
            .map(|(module, jar)| vlie_salsa::PatchArchive {
                module: smol_str::SmolStr::new(module),
                path: jar.path.clone(),
            })
            .collect();
        let has_kotlin = files
            .iter()
            .any(|file| matches!(file.language, Language::Kotlin | Language::KotlinScript));
        let per_module_compilations = !header.test_modules.is_empty()
            || !header.no_stdlib_modules.is_empty()
            || !own_source_paths.is_empty()
            || !module_assignments.is_empty() && (has_kotlin || has_any_output_dir);
        if per_module_compilations {
            let id = |module: &str| vlie_salsa::CompilationId {
                module: module.into(),
                name: "main".into(),
            };
            let mut by_file = BTreeMap::new();
            let mut compilations = BTreeMap::new();
            for &file_id in &file_ids {
                let comp_id = if let Some(module) = module_assignments.get(&file_id) {
                    id(module.as_str())
                } else if header.no_module_source_path
                    || !patches.is_empty()
                    || class_output_dir.is_some()
                {
                    id(":fixture")
                } else {
                    continue;
                };
                let effective_output = module_output_dirs
                    .get(&comp_id.module)
                    .cloned()
                    .or_else(|| class_output_dir.clone());
                let archives = header
                    .no_stdlib_modules
                    .iter()
                    .any(|m| m.as_str() == comp_id.module.as_str())
                    .then(std::sync::Arc::default);
                compilations
                    .entry(comp_id.clone())
                    .or_insert_with(|| vlie_salsa::Compilation {
                        archives,
                        depends_on: Vec::new(),
                        platform: None,
                        patches: std::sync::Arc::clone(&patches),
                        kotlinc: kotlinc.clone(),
                        class_output_dir: effective_output.into(),
                        ..Default::default()
                    });
                by_file.insert(file_id, comp_id);
            }
            for (module, deps) in &mut module_dependencies {
                let compilation = compilations
                    .get_mut(&id(module))
                    .ok_or_else(|| HeaderError {
                        line: 1,
                        message: format!("no fixture file belongs to module {module:?}"),
                    })?;
                for dep in deps {
                    if let Some(friend) = dep.strip_prefix("friend:") {
                        compilation.friend_compilations.push(id(friend));
                        *dep = friend.into();
                    } else if let Some(parent) = dep.strip_prefix("refines:") {
                        compilation.kmp_depends_on.push(id(parent));
                        *dep = parent.into();
                    }
                    compilation.depends_on.push(id(dep));
                }
            }
            let tests = header.test_modules.iter().map(|m| id(m)).collect();
            let table = vlie_salsa::FileCompilations::builder(by_file, compilations)
                .tests(tests)
                .new(db.db());
            vlie_salsa::Db::set_file_compilations(db.db_mut(), table);
        } else if header.no_module_source_path
            || !patches.is_empty()
            || class_output_dir.is_some()
            || (kotlinc.is_some() && has_kotlin)
        {
            let id = vlie_salsa::CompilationId {
                module: smol_str::SmolStr::new(":fixture"),
                name: smol_str::SmolStr::new("main"),
            };
            let by_file = file_ids.iter().map(|&f| (f, id.clone())).collect();
            let compilation = vlie_salsa::Compilation {
                archives: None,
                depends_on: Vec::new(),
                platform: None,
                patches,
                kotlinc,
                class_output_dir: class_output_dir.into(),
                ..Default::default()
            };
            let compilations = BTreeMap::from([(id, compilation)]);
            let compilations = vlie_salsa::FileCompilations::new(db.db(), by_file, compilations);
            vlie_salsa::Db::set_file_compilations(db.db_mut(), compilations);
        }
        if !placements.is_empty() {
            let placements = vlie_salsa::ModulePlacements::new(db.db(), placements);
            vlie_salsa::Db::set_module_placements(db.db_mut(), placements);
        }
        if !module_assignments.is_empty() {
            let assignments = vlie_salsa::ModuleAssignments::new(
                db.db(),
                module_assignments,
                module_dependencies,
            );
            db.db_mut().set_module_assignments(assignments);
        }
        if javac_version.is_some()
            || header.release.is_some()
            || header.source.is_some()
            || header.language_version.is_some()
            || !header.kotlin_args.is_empty()
            || header.preview
            || force_preview
        {
            let mut versions = TargetVersions {
                java: compiler,
                java_compiler: compiler,
                java_preview: header.preview,
                java_force_preview: force_preview,
                java_release: header.release.is_some(),
                // Apply the same feature switches a synced Kotlin module uses.
                kotlin_features: vlie_core::KotlinFeatures::from_compiler_args(&header.kotlin_args),
                ..TargetVersions::default()
            };
            if let Some(level) = header.release.or(header.source) {
                versions.java = level;
            }
            if let Some(version) = header.language_version {
                versions.kotlin = version;
            }
            let versions = vlie_salsa::LanguageVersions::new(db.db(), BTreeMap::new(), versions);
            db.db_mut().set_language_versions(versions);
        }
        config::apply_fixture_config(&mut db, &header)?;
        Ok(GoldWriter {
            source: source.to_string(),
            files,
            source_files,
            file_ids,
            header,
            db,
            diags: Vec::new(),
            sections: Vec::new(),
        })
    }

    fn primary_index(&self) -> usize {
        self.files.len() - 1
    }

    /// Run the lexer, parser, and syntax analysis on every embedded file.
    ///
    /// Produces `## Lexer [name]` + `## CST [name]` sections per file (no
    /// label for single-file fixtures).
    pub fn lex_parse(mut self) -> Self {
        for index in 0..self.files.len() {
            let file = &self.files[index];
            let (file_diags, lexer_sec, cst_sec) = lex_parse::run(
                &self.logical_path(index),
                &file.content,
                file.language,
                self.label(index),
            );
            self.diags.extend(
                file_diags
                    .into_iter()
                    .map(|diag| GoldDiag { diag, file: index }),
            );
            self.sections.push(lexer_sec);
            self.sections.push(cst_sec);
        }
        self
    }

    /// Lower HIR for all functions/methods in the primary file.
    ///
    /// Produces `## HIR (label)` + `## Scopes (label)` sections per function.
    pub fn hir(mut self) -> Self {
        let (file_diags, sections) =
            hir::run(&self.db, self.primary_file(), self.primary_language());
        self.push_primary_diags(file_diags);
        self.sections.extend(sections);
        self
    }

    /// Run type inference for all functions/methods in the primary file.
    ///
    /// Produces `## Inference: label` sections per function.
    pub fn infer(mut self) -> Self {
        let primary = self.primary_index();
        let (file_diags, sections) = infer::run(
            &self.db,
            self.primary_file(),
            self.file_ids[primary],
            self.primary_language(),
            &self.files[primary].content,
        );
        self.push_primary_diags(file_diags);
        self.sections.extend(sections);
        self
    }

    /// Run `file_import_map` on the primary file.
    ///
    /// Produces a `## FileImportMap` section. Import-map diagnostics are
    /// collected into the unified `## Diagnostics` block.
    pub fn import_map(mut self) -> Self {
        let (file_diags, section) = resolve::run_import_map(&self.db, self.primary_file());
        self.push_primary_diags(file_diags);
        self.sections.push(section);
        self
    }

    /// Resolve every `Expr::Path` and `Expr::FieldAccess` chain in the `test`
    /// function of the primary file.
    ///
    /// Produces a `## Resolution` section.
    pub fn resolution(mut self) -> Self {
        let primary = self.primary_index();
        let section =
            resolve::run_resolution(&self.db, self.primary_file(), &self.files[primary].content);
        self.sections.push(section);
        self
    }

    /// Collect names visible at the root scope of the `test` function.
    ///
    /// Produces `## VisibleNames (Value)` + `## VisibleNames (Type)` sections.
    pub fn visible_names(mut self) -> Self {
        let primary = self.primary_index();
        let sections =
            resolve::run_visible_names(&self.db, self.primary_file(), &self.files[primary].content);
        self.sections.extend(sections);
        self
    }

    fn push_primary_diags(&mut self, diags: Vec<Diagnostic>) {
        let file = self.primary_index();
        self.diags
            .extend(diags.into_iter().map(|diag| GoldDiag { diag, file }));
    }

    /// The internal `TestDb`, with the fixture loaded and the workspace sealed.
    ///
    /// Lets a higher-level crate (e.g. `vlie-testsuite`) run a full-pipeline
    /// query such as `vlie_analysis::all_diagnostics` on the *same* database the
    /// structural sections were built from, then feed the result back via
    /// [`GoldWriter::with_diagnostics`]. `vlie-gold` itself cannot depend on the
    /// analysis crates (it sits below them), so it exposes the db instead.
    pub fn test_db(&self) -> &TestDb {
        &self.db
    }

    /// The primary (last) embedded file — the one HIR/infer/resolve analyze.
    pub fn primary_file(&self) -> SourceFile {
        self.source_files[self.primary_index()]
    }

    /// The language of the primary (last) embedded file.
    pub fn primary_language(&self) -> Language {
        self.files[self.primary_index()].language
    }

    /// The fixture's `//!` header.
    pub fn header(&self) -> &FixtureHeader {
        &self.header
    }

    /// The embedded files, in fixture order; the last is the primary file.
    pub fn files(&self) -> &[FixtureFile] {
        &self.files
    }

    /// Give the fixture's one file the byte sequences decoding its bytes
    /// couldn't map, as reading it from disk does (ADR-0546).
    ///
    /// The sequences' offsets are in the whole fixture's text, so only a
    /// fixture that is one unmarked file can carry them.
    pub fn set_undecodable(
        &mut self,
        undecodable: std::sync::Arc<vlie_core::Undecodable>,
    ) -> Result<(), String> {
        let whole = matches!(&self.files[..], [file] if file.content == self.source);
        if !whole {
            return Err(
                "a fixture with bytes its encoding can't map is one file without a marker, \
                 because the sequences' positions are in the whole fixture"
                    .into(),
            );
        }
        let file = self.primary_file();
        self.db.set_file_undecodable(file, Some(undecodable));
        Ok(())
    }

    /// The database handle of the embedded file at `index` in [`Self::files`].
    pub fn source_file(&self, index: usize) -> SourceFile {
        self.source_files[index]
    }

    /// Replaces the text of the embedded file at `index` in this writer's
    /// database, the way an editor change sets the file's Salsa input, so the
    /// next query sees the edit and memos built before it are revalidated
    /// (REQ-9444).
    pub fn set_file_text(&mut self, index: usize, text: &str) {
        self.db.set_file_text(self.source_files[index], text);
        // Positions shown after an edit count from the file's original first
        // fixture line, because the edited text is no longer part of the
        // fixture as a reader sees it.
        self.files[index].content = text.to_string();
    }

    /// The section label of the embedded file at `index`: its marker name in a
    /// multi-file fixture, or `None` when the fixture holds one file.
    pub fn label(&self, index: usize) -> Option<&str> {
        if self.files.len() > 1 {
            self.files[index].name.as_deref()
        } else {
            None
        }
    }

    /// The logical workspace path of the embedded file at `index`: its marker
    /// name, or `src/<fixture>` for a file with no marker. It decides what the
    /// parser reads the file as, such as a `module-info.java` descriptor, and
    /// is not the section label, which a single-file fixture leaves out.
    pub fn logical_path(&self, index: usize) -> smol_str::SmolStr {
        self.source_files[index].path(self.db.db()).clone()
    }

    fn file_text(&self, index: usize) -> FileText<'_> {
        let file = &self.files[index];
        FileText {
            content: &file.content,
            first_line: file.first_line,
        }
    }

    fn text_of(&self, id: FileId) -> Option<FileText<'_>> {
        let index = self.file_ids.iter().position(|&f| f == id)?;
        Some(self.file_text(index))
    }

    /// Where `diag`, a diagnostic of the primary file, starts in the whole
    /// fixture.
    pub fn start_of(&self, diag: &Diagnostic) -> LineCol {
        self.file_text(self.primary_index())
            .line_col(u32::from(diag.range.start()) as usize)
    }

    /// Where `diag`, a diagnostic of the embedded file at `index`, lies in
    /// the whole fixture, for comparison with the recorded verdict.
    pub fn locate(&self, index: usize, diag: &Diagnostic) -> LocatedDiagnostic {
        let text = self.file_text(index);
        LocatedDiagnostic {
            code: diag.code(),
            severity: diag.kind.default_severity(),
            start_line: text.line_col(u32::from(diag.range.start()) as usize).line,
            javac_line: text.line_col(u32::from(diag.reported_at()) as usize).line,
        }
    }

    /// Whether `diag`, a diagnostic of the primary file, starts on a
    /// significant token rather than on whitespace or a comment (REQ-9408).
    ///
    /// A non-empty range that holds no significant token, such as an
    /// unterminated comment, marks trivia on purpose and passes, as the
    /// positioning rule leaves it. An empty range marks a point between two
    /// tokens and passes when the token on either side is significant, or
    /// when it is the end of the file.
    pub fn starts_on_significant_token(&self, diag: &Diagnostic) -> bool {
        let root = vlie_parse_queries::queries::full_cst(self.db.db(), self.primary_file()).cst();
        let range = diag.range;
        if range.end() > root.text_range().end() {
            return false;
        }
        if range.is_empty() {
            // The end of the file is where javac reports a construct the file
            // ends inside, the place of its end-of-input token.
            if range.start() == root.text_range().end() {
                return true;
            }
            return match vlie_parse_queries::positioning::token_at_offset(&root, range.start()) {
                TokenAtOffset::None => true,
                TokenAtOffset::Single(token) => !token.kind().is_trivia(),
                TokenAtOffset::Between(left, right) => {
                    !left.kind().is_trivia() || !right.kind().is_trivia()
                }
            };
        }
        vlie_parse_queries::positioning::significant_range(&root, range).start() == range.start()
    }

    /// A `## <heading>` block for `diags`, all of the primary file: the count,
    /// then one row per diagnostic sorted by start position. The diagnostics
    /// gold uses the heading `Diagnostics`.
    pub fn format_diagnostics(&self, heading: &str, diags: &[Diagnostic]) -> String {
        let primary = self.primary_index();
        let rows: Vec<GoldDiag> = diags
            .iter()
            .cloned()
            .map(|diag| GoldDiag {
                diag,
                file: primary,
            })
            .collect();
        self.diagnostics_block(heading, rows)
    }

    fn diagnostics_block(&self, heading: &str, mut diags: Vec<GoldDiag>) -> String {
        use std::fmt::Write as _;

        let mut out = format!("\n## {heading}\n");
        let _ = writeln!(out, "  (count: {})", diags.len());
        diags.sort_by_cached_key(|d| {
            self.file_text(d.file)
                .line_col(u32::from(d.diag.range.start()) as usize)
        });
        for gd in &diags {
            out.push_str(&diag::format_row(
                self.file_text(gd.file),
                &gd.diag,
                &|id| self.text_of(id),
            ));
        }
        out
    }

    /// The `## Source` section: the whole fixture, verbatim.
    pub fn source_section(&self) -> String {
        let mut out = String::from("## Source\n");
        out.push_str(&self.source);
        if !self.source.ends_with('\n') {
            out.push('\n');
        }
        out
    }

    /// Replace the accumulated per-stage diagnostics with an externally computed
    /// set (e.g. the authoritative `vlie_analysis::all_diagnostics`), all of the
    /// primary file.
    ///
    /// Use this when the caller has a single authoritative diagnostic stream and
    /// wants the structural sections from the stage builders but the unified
    /// `## Diagnostics` block from that stream.
    pub fn with_diagnostics(mut self, diags: impl IntoIterator<Item = Diagnostic>) -> Self {
        let file = self.primary_index();
        self.diags = diags
            .into_iter()
            .map(|diag| GoldDiag { diag, file })
            .collect();
        self
    }

    /// Assemble the final gold output string: `## Source`, `## Diagnostics`,
    /// then every section the stage builders added, in the order they ran.
    pub fn finish(mut self) -> String {
        let diags = std::mem::take(&mut self.diags);
        let mut out = self.source_section();
        out.push_str(&self.diagnostics_block("Diagnostics", diags));
        for section in &self.sections {
            out.push_str(section);
        }
        out
    }
}
