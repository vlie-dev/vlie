// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Salsa inputs: SourceFile, DiagnosticsConfig, ClasspathInput, and workspace metadata.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use rustc_hash::FxHashMap;
use smol_str::SmolStr;

use vlie_common::{
    Category, ContentHash, DiagnosticGroup, FileId, Language, Severity, SourceOrigin,
    TargetVersions,
};

#[salsa::input]
pub struct SourceFile {
    #[returns(clone)]
    pub file_id: FileId,
    /// Raw text backing: either eagerly loaded UTF-8 text or an on-demand
    /// loader behind [`Self::content_hash`]. Consumers read through
    /// [`Self::content`] so lazy files load and verify on first use.
    #[returns(ref)]
    pub text: crate::SourceText,
    #[returns(clone)]
    pub content_hash: ContentHash,
    #[returns(clone)]
    pub language: Language,
    /// Logical path of this file within the workspace, using `/` separators
    /// (e.g. `moduleA/com/example/Foo.java`). Drives source-root / module
    /// attribution: a `module-info.java` at `<dir>/module-info.java` roots a
    /// module at `<dir>`, and every file whose path lies under `<dir>` belongs
    /// to it. May be empty for a synthetic file with no meaningful location.
    #[returns(ref)]
    pub path: smol_str::SmolStr,
    /// The full parse an open document's last edit applied to, with that
    /// edit, so the full parse can reparse only the block the edit touched
    /// (REQ-9883). `None` for a closed file, or after a change that isn't one
    /// edit, such as a reload from disk.
    #[default]
    #[returns(clone)]
    pub reparse_base: Option<Arc<ReparseBase>>,
    /// The item tree the persistent store held for this file, read on start
    /// (REQ-9895). The item tree query uses it only while `content_hash`
    /// equals the hash it was stored under, so a result never depends on
    /// whether the store was warm (REQ-8304).
    #[default]
    #[returns(clone)]
    pub persisted: Option<Persisted>,
    /// The byte sequences the file's encoding couldn't map when eager `text`
    /// was read from disk, each at the U+FFFD that stands for it (REQ-8271).
    /// Consumers read through [`Self::undecodable`] so lazy files return the
    /// record produced when their text is decoded on demand.
    #[default]
    #[returns(clone)]
    pub raw_undecodable: Option<Arc<vlie_common::Undecodable>>,
    /// Content-addressed in-memory artifacts shared across sibling worktrees
    /// for files with identical `(content_hash, language)`. Queries read and
    /// populate it only while `content_hash` and `language` still match.
    #[default]
    #[returns(clone)]
    pub shared: Option<SharedContent>,
}

impl SourceFile {
    /// Returns the file's decoded UTF-8 source text.
    ///
    /// For eagerly loaded files, returns the stored text directly. For lazy
    /// files, reads and decodes the file on first use, verifies its hash
    /// against [`Self::content_hash`], and caches the verified result. On a
    /// hash mismatch or load failure, reports the change through the VFS
    /// pipeline and unwinds with [`salsa::Cancelled::Local`].
    pub fn content(self, db: &dyn crate::Db) -> &Arc<str> {
        match self.text(db) {
            crate::SourceText::Loaded(content) => content,
            crate::SourceText::Lazy(lazy) => {
                let expected_hash = self.content_hash(db);
                &lazy.load(db, expected_hash).content
            }
        }
    }

    /// Returns the byte sequences the file's encoding could not map when read
    /// from disk (`REQ-8271`).
    ///
    /// For eager files, reads [`Self::raw_undecodable`]; for lazy files,
    /// returns the record produced by the on-demand decode (triggering the
    /// load if needed).
    pub fn undecodable(self, db: &dyn crate::Db) -> Option<Arc<vlie_common::Undecodable>> {
        match self.text(db) {
            crate::SourceText::Loaded(_) => self.raw_undecodable(db),
            crate::SourceText::Lazy(lazy) => {
                let expected_hash = self.content_hash(db);
                lazy.load(db, expected_hash).undecodable.clone()
            }
        }
    }

    /// Observational check of whether this file's text is already loaded in
    /// memory, without triggering a lazy disk read or registering a Salsa query
    /// dependency.
    ///
    /// For tests and observability only: a `#[salsa::tracked]` query must never
    /// branch on this because loading populates the cache without bumping a
    /// Salsa revision.
    pub fn is_loaded(self, db: &dyn crate::Db) -> bool {
        let (_, text, ..) = Self::ingredient(db).leak_fields(db.zalsa(), self);
        text.is_loaded()
    }

    /// Path for observational tracing. Like Salsa's input debug formatting,
    /// this reads the input fields without registering a query dependency.
    /// Use the tracked [`Self::path`] for any computation of a query result.
    pub fn trace_path(self, db: &dyn crate::Db) -> &str {
        let (_, _, _, _, path, ..) = Self::ingredient(db).leak_fields(db.zalsa(), self);
        path.as_str()
    }
}

/// Content-addressed in-memory artifact cache attached to a [`SourceFile`].
///
/// Values are type-erased as `Arc<dyn Any + Send + Sync>` so `vlie-salsa`
/// remains below `vlie-def` and `vlie-service`.
pub trait SharedArtifacts: Send + Sync {
    /// Cached `Arc<ItemTree>`, if already extracted for this `(content_hash, language)`.
    fn item_tree(&self) -> Option<Arc<dyn std::any::Any + Send + Sync>>;

    /// Record `Arc<ItemTree>` for this `(content_hash, language)` if not already present.
    fn set_item_tree(&self, tree: Arc<dyn std::any::Any + Send + Sync>);

    /// Cached `Arc<WordFilter>`, if already built for this `(content_hash, language)`.
    fn word_filter(&self) -> Option<Arc<dyn std::any::Any + Send + Sync>>;

    /// Record `Arc<WordFilter>` for this `(content_hash, language)` if not already present.
    fn set_word_filter(&self, filter: Arc<dyn std::any::Any + Send + Sync>);
}

/// Handle to content-addressed artifacts interned for one `(content_hash, language)`.
///
/// Queries read through it only while the file's `content_hash` and `language`
/// still match the recorded key.
#[derive(Clone)]
pub struct SharedContent {
    /// Content hash the shared artifacts correspond to.
    pub content_hash: ContentHash,
    /// Language the shared artifacts correspond to.
    pub language: Language,
    /// Shared artifact slots held in the daemon interner.
    pub artifacts: Arc<dyn SharedArtifacts>,
}

impl SharedContent {
    /// Returns the shared artifact handle when `hash` and `language` match.
    #[inline]
    pub fn matching(
        &self,
        hash: ContentHash,
        language: Language,
    ) -> Option<&Arc<dyn SharedArtifacts>> {
        (!hash.is_unknown() && self.content_hash == hash && self.language == language)
            .then_some(&self.artifacts)
    }
}

impl std::fmt::Debug for SharedContent {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SharedContent")
            .field("content_hash", &self.content_hash)
            .field("language", &self.language)
            .finish_non_exhaustive()
    }
}

impl PartialEq for SharedContent {
    fn eq(&self, other: &Self) -> bool {
        self.content_hash == other.content_hash
            && self.language == other.language
            && Arc::ptr_eq(&self.artifacts, &other.artifacts)
    }
}

impl Eq for SharedContent {}
/// Lazy reader backing [`Persisted`] per-file index inputs (ADR-0452).
///
/// Decodes stored values directly in place from the workspace store's memory
/// map on demand instead of eagerly deserializing every table onto the Rust
/// heap at startup.
pub trait PersistedReader: Send + Sync {
    /// Invokes `f` on the checksummed bytes under `(table, key)`. Returns true
    /// on a hit that passes validation. A false result from `f` quarantines the store.
    fn read_bytes(&self, table: &str, key: &[u8], f: &mut dyn FnMut(&[u8]) -> bool) -> bool;

    /// The digest that names the file at `path` as `compilation` compiles it
    /// in the backing store, for the tables whose values depend on them. A
    /// query passes both as the database holds them now, so a file that moves
    /// or changes its compilation after its handle was attached reads nothing
    /// of the one it was.
    fn identity(&self, path: &str, compilation: Option<&CompilationId>) -> [u8; 16];

    /// Returns `true` when the backing store has been marked corrupt and can
    /// no longer serve valid persisted values.
    fn is_corrupt(&self) -> bool;
}

/// Persisted per-file index handle attached to a [`SourceFile`] on warm start
/// (ADR-0434, ADR-0452).
///
/// Queries read through it only while `content_hash` still matches the file's
/// current content hash (REQ-8304) and the requested table bit is set in
/// `tables_mask`.
#[derive(Clone)]
pub struct Persisted {
    /// The content hash the values were stored under.
    pub content_hash: ContentHash,
    /// Bitmask of tables present for this file when the store was probed.
    pub tables_mask: u16,
    /// Shared handle to the backing store, queried lazily on demand.
    pub reader: Arc<dyn PersistedReader>,
}

impl Persisted {
    /// Returns `true` if the bit for a table was present when this handle was
    /// attached and the backing store is still healthy.
    #[inline]
    pub fn has_table(&self, table_bit: u16) -> bool {
        (self.tables_mask & table_bit) != 0 && !self.reader.is_corrupt()
    }
}

impl std::fmt::Debug for Persisted {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Persisted")
            .field("content_hash", &self.content_hash)
            .field("tables_mask", &self.tables_mask)
            .finish_non_exhaustive()
    }
}

impl PartialEq for Persisted {
    fn eq(&self, other: &Self) -> bool {
        self.content_hash == other.content_hash
            && self.tables_mask == other.tables_mask
            && Arc::ptr_eq(&self.reader, &other.reader)
    }
}

impl Eq for Persisted {}

/// Owned, parser-independent snapshot of a file's token stream, offsets,
/// lexer diagnostics, and encoded restart checkpoints carried across an
/// open-document edit in [`ReparseBase`] (REQ-6215).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TokenCacheSnapshot {
    /// Content hash of the previous revision's text this snapshot was updated
    /// from (`ReparseBase::old_text`).
    pub base_content_hash: ContentHash,
    /// Content hash of `source`, the edited text this snapshot describes.
    pub content_hash: ContentHash,
    /// Language the snapshot was lexed with.
    pub language: Language,
    /// Source text covered by `tokens`, `offsets`, and `diagnostics`.
    pub source: Arc<str>,
    /// Lossless token stream for `source`.
    pub tokens: Arc<[vlie_common::Token]>,
    /// Cumulative byte start offset of each token in `tokens`.
    pub offsets: Arc<[u32]>,
    /// Lexer diagnostics for `source`.
    pub diagnostics: Arc<[vlie_common::Diagnostic]>,
    /// Parser-owned stateful restart checkpoints encoded as opaque bytes so
    /// `vlie-salsa` depends on no lexer internals.
    pub checkpoints: Arc<[u8]>,
}

/// An open document's previous full and diet parses, its updated token
/// snapshot, and the one edit that turned its text into the current one
/// (REQ-9883, REQ-9912, REQ-6215).
///
/// It holds a green tree and owned token data, which are `Send + Sync` and
/// position-free, never a `SyntaxNode`, so it may live in a Salsa input.
#[derive(Debug, PartialEq, Eq)]
pub struct ReparseBase {
    /// The language used to parse the previous trees.
    pub language: Language,
    /// The previous full parse's green tree.
    pub green: rowan::GreenNode,
    /// The previous full parse's errors.
    pub errors: Arc<[vlie_common::Diagnostic]>,
    /// The previous diet parse's green tree.
    pub diet_green: rowan::GreenNode,
    /// The previous diet parse's errors.
    pub diet_errors: Arc<[vlie_common::Diagnostic]>,
    /// The text the previous parse read.
    pub old_text: Arc<str>,
    /// The range of `old_text` the edit replaced.
    pub edit_range: rowan::TextRange,
    /// The text the edit put there.
    pub inserted: Arc<str>,
    /// Incrementally updated token snapshot for the edited text, when
    /// available.
    pub tokens: Option<Arc<TokenCacheSnapshot>>,
}

#[salsa::input]
pub struct DiagnosticsConfig {
    #[returns(ref)]
    pub disabled_rules: BTreeSet<String>,
    #[returns(ref)]
    pub disabled_categories: BTreeSet<Category>,
    #[returns(ref)]
    pub severity_overrides: BTreeMap<String, Severity>,
    #[returns(ref)]
    pub category_overrides: BTreeMap<Category, Severity>,
    /// `.vlie.toml`'s `[lint].enabled` — the least-specific tier. `false`
    /// disables every configurable diagnostic with no more specific
    /// disable/override match. Defaults to `true` (permissive) until #272
    /// wires an actual `.vlie.toml` value in.
    #[returns(clone)]
    pub lint_enabled: bool,
    /// `.vlie.toml`'s `[lint].severity` — the least-specific tier's fallback
    /// severity for a configurable diagnostic with no more specific match.
    #[returns(clone)]
    pub lint_default_severity: Option<Severity>,
    /// `vlie check --min-severity`: the least severe level the run reports.
    /// A configurable diagnostic that resolves below it is off for the run,
    /// so its check doesn't run either (REQ-3915).
    #[returns(clone)]
    pub min_severity: Option<Severity>,
    /// `.vlie.toml`'s `[lint].generated`: whether configurable diagnostics, lints
    /// and compiler warnings, run on generated source. Off by default; a
    /// diagnostic that isn't configurable is reported there regardless.
    #[default]
    #[returns(clone)]
    pub lint_generated: bool,
    /// `.vlie.toml`'s `[lint.rules."<code>"]` per-rule parameters, keyed by
    /// rule code and then parameter name.
    #[default]
    #[returns(ref)]
    pub rule_params: BTreeMap<SmolStr, BTreeMap<SmolStr, vlie_common::RuleParamValue>>,
    /// `.vlie.toml`'s `[lint.groups]` overrides (`None` disables the group,
    /// `Some(level)` enables and sets its severity).
    #[default]
    #[returns(ref)]
    pub group_overrides: BTreeMap<DiagnosticGroup, Option<Severity>>,
    /// Loaded baseline matcher from `[lint].baseline` (or CLI `--baseline`).
    /// Filters delivered diagnostics only; never read by `check_enabled` or
    /// `all_diagnostics`, so editing the baseline invalidates no analysis memos.
    #[default]
    #[returns(clone)]
    pub baseline: Option<Arc<crate::Baseline>>,
}

impl DiagnosticsConfig {
    /// Turn on every configurable diagnostic, as a configuration naming each
    /// code would: nothing is disabled, no severity floor applies, generated
    /// files are linted too, and each configurable code without a configured
    /// level takes its default one.
    /// Set it before the first query runs, so no memo is built with a check
    /// off.
    pub fn enable_all(self, db: &mut dyn salsa::Database) {
        use salsa::Setter as _;
        let mut overrides = self.severity_overrides(db).clone();
        for kind in vlie_common::DiagnosticKind::ALL {
            if kind.configurable() {
                overrides
                    .entry(kind.code().to_string())
                    .or_insert_with(|| kind.default_severity());
            }
        }
        let durability = salsa::Durability::MEDIUM;
        self.set_severity_overrides(db)
            .with_durability(durability)
            .to(overrides);
        self.set_disabled_rules(db)
            .with_durability(durability)
            .to(BTreeSet::new());
        self.set_disabled_categories(db)
            .with_durability(durability)
            .to(BTreeSet::new());
        self.set_group_overrides(db)
            .with_durability(durability)
            .to(BTreeMap::new());
        self.set_lint_enabled(db)
            .with_durability(durability)
            .to(true);
        self.set_min_severity(db)
            .with_durability(durability)
            .to(None);
        self.set_lint_generated(db)
            .with_durability(durability)
            .to(true);
    }

    /// Whether the check that reports `kind` runs under this config, in a
    /// file where `kind`'s level before any override is `base`: its severity
    /// resolves to a level, that level is at least `min_severity`, and either
    /// `[lint.rules]` names the code, a `[lint.groups]` level enables it, or
    /// `lint_on` says the compilation's javac enables its lint category.
    pub fn runs(
        self,
        db: &dyn crate::Db,
        kind: vlie_common::DiagnosticKind,
        base: Severity,
        origin: impl FnOnce() -> SourceOrigin,
        lint_on: impl FnOnce() -> bool,
    ) -> bool {
        let Some(severity) = self.resolve_severity_in(db, kind, base, origin()) else {
            return false;
        };
        let enabled_by_config = self.severity_overrides(db).contains_key(kind.code())
            || matches!(
                vlie_common::SeverityOverrides::resolve_group_setting(
                    self.group_overrides(db),
                    kind
                ),
                Some(Some(_))
            );
        self.min_severity(db).is_none_or(|floor| severity <= floor)
            && (enabled_by_config || lint_on())
    }

    /// Resolves the effective severity for `kind` against this config, in a
    /// file where its level before any override is `base`
    /// ([`crate::diagnostic_level`]) — see
    /// [`vlie_common::SeverityOverrides::resolve`] for the precedence rules.
    pub fn resolve_severity(
        self,
        db: &dyn crate::Db,
        kind: vlie_common::DiagnosticKind,
        base: Severity,
    ) -> Option<Severity> {
        self.resolve_severity_in(db, kind, base, SourceOrigin::Written)
    }

    /// [`resolve_severity`](Self::resolve_severity) in a file of `origin`: a
    /// configurable diagnostic in a generated file is off unless
    /// `[lint].generated` is on.
    pub fn resolve_severity_in(
        self,
        db: &dyn crate::Db,
        kind: vlie_common::DiagnosticKind,
        base: Severity,
        origin: SourceOrigin,
    ) -> Option<Severity> {
        self.decide_severity_in(db, kind, base, origin).level
    }

    /// [`resolve_severity_in`](Self::resolve_severity_in) with the tier that
    /// decided the level.
    pub fn decide_severity_in(
        self,
        db: &dyn crate::Db,
        kind: vlie_common::DiagnosticKind,
        base: Severity,
        origin: SourceOrigin,
    ) -> vlie_common::SeverityDecision {
        vlie_common::SeverityOverrides {
            disabled_rules: self.disabled_rules(db),
            disabled_categories: self.disabled_categories(db),
            severity_overrides: self.severity_overrides(db),
            category_overrides: self.category_overrides(db),
            group_overrides: self.group_overrides(db),
            lint_enabled: self.lint_enabled(db),
            lint_default_severity: self.lint_default_severity(db),
            // Read only where it decides, so a written file's queries don't
            // depend on the setting.
            lint_generated: origin == SourceOrigin::Generated && self.lint_generated(db),
        }
        .decide_in(kind, base, origin)
    }
}

/// Per-file Java/Kotlin target versions, resolved from project-model detection.
///
/// Modules with different `sourceCompatibility`/`jvmTarget` settings (a
/// multi-module Gradle/Maven workspace) get different entries in `overrides`;
/// files with no entry (no build-system detection, or a module that declared
/// no version) fall back to `default`. See
/// `project/specs/SPC-0180-target-language-versions.md`.
#[salsa::input]
pub struct LanguageVersions {
    #[returns(ref)]
    pub overrides: BTreeMap<FileId, TargetVersions>,
    #[returns(clone)]
    pub default: TargetVersions,
    /// Detected compiler before raising an unpinned default to its target level.
    /// Retained across configuration reloads so lowering the target can restore it.
    #[default]
    #[returns(clone)]
    pub detected_compiler: Option<vlie_common::JavaVersion>,
}

impl LanguageVersions {
    /// Resolves the target versions for `file`, falling back to `default(db)`
    /// when no module-specific override was recorded for it.
    pub fn resolve(self, db: &dyn crate::Db, file: FileId) -> TargetVersions {
        self.overrides(db)
            .get(&file)
            .copied()
            .unwrap_or_else(|| self.default(db))
    }
}

/// Per-file Gradle/Maven build-module identity, when known.
///
/// `vlie_workspace::bootstrap_workspace` fills it from the synced or
/// convention modules, one id per build module, and gold fixtures from their
/// `// MODULE:` lines. A file with no entry, such as one only the workspace
/// root's catch-all found, has an *unknown* module, and every consumer must
/// treat unknown as "never fires" rather than "different module", which is
/// sound by under-reporting.
#[salsa::input]
pub struct ModuleAssignments {
    #[returns(ref)]
    pub by_file: BTreeMap<FileId, SmolStr>,
    /// The modules each module depends on, in the order the project model
    /// lists them, for every module whose edges the model states (ADR-0387).
    /// A module with no entry has unknown edges and sees every module's
    /// types, because a sync that records no edges can't say what a module
    /// is compiled against.
    #[returns(ref)]
    pub dependencies: BTreeMap<SmolStr, Vec<SmolStr>>,
    /// Plugin-declared JPMS module names (generated `module-info` or manifest
    /// `Automatic-Module-Name`) keyed by build module id, for workspace
    /// modules whose compiled sources contain no `module-info.java` (REQ-6964).
    #[default]
    #[returns(ref)]
    pub declared_modules: BTreeMap<SmolStr, SmolStr>,
    /// Canonical logical paths of generated source roots in the build model.
    #[default]
    #[returns(ref)]
    pub generated_roots: BTreeSet<SmolStr>,
    /// Canonical logical paths of the workspace roots, below which the
    /// conventional generated-source directories are matched.
    #[default]
    #[returns(ref)]
    pub workspace_roots: BTreeSet<SmolStr>,
}

impl ModuleAssignments {
    /// Whether a source root the build model declares generated holds this
    /// path, in any compilation.
    pub fn is_declared_generated(self, db: &dyn crate::Db, source: SourceFile) -> bool {
        self.is_declared_generated_path(db, source.path(db).as_str())
    }

    /// Whether a source root the build model declares generated holds
    /// `path`, a path that need not name a workspace file.
    pub fn is_declared_generated_path(self, db: &dyn crate::Db, path: &str) -> bool {
        self.generated_roots(db)
            .iter()
            .any(|root| vlie_common::below_logical_root(path, root).is_some())
    }

    /// `path` relative to the outermost workspace root that holds it, or
    /// `path` itself where none does.
    pub fn below_workspace_root<'a>(self, db: &dyn crate::Db, path: &'a str) -> &'a str {
        self.workspace_roots(db)
            .iter()
            .filter_map(|root| vlie_common::below_logical_root(path, root))
            .max_by_key(|below| below.len())
            .unwrap_or(path)
    }

    /// Returns the module id assigned to `file`, or `None` if unknown.
    pub fn module_of(self, db: &dyn crate::Db, file: FileId) -> Option<SmolStr> {
        self.by_file(db).get(&file).cloned()
    }

    /// Whether the build model has the module `module`: one with a file or
    /// with stated dependencies.
    pub fn has_module(self, db: &dyn crate::Db, module: &str) -> bool {
        self.dependencies(db).contains_key(module)
            || self.by_file(db).values().any(|assigned| assigned == module)
    }
}

/// A compilation's identity: its module and its name within the module,
/// such as `main`, `test` or a Kotlin multiplatform target (ADR-0437).
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct CompilationId {
    /// The module id, as [`ModuleAssignments`] records it.
    pub module: SmolStr,
    /// The compilation's name within the module.
    pub name: SmolStr,
}

/// The published identity of an archive resolved by the build.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct MavenCoordinates {
    /// The build's `group:artifact:version` identifier.
    pub gav: SmolStr,
    /// Optional classifier of this artifact.
    pub classifier: Option<SmolStr>,
}

/// What one compilation compiles against.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct Compilation {
    /// Platform and ABI visible to this view.
    pub target_platform: vlie_common::TargetPlatform,
    /// Compilations granting this compilation internal access.
    pub friend_compilations: Vec<CompilationId>,
    /// Direct Kotlin refinement edges, kept distinct from ordinary classpath edges.
    pub kmp_depends_on: Vec<CompilationId>,
    /// The Kotlin compiler invocation for this view.
    pub kotlinc: Option<Arc<crate::KotlincOptions>>,
    /// Shared module coordinates. Only entries in this compilation's archives are visible.
    pub coordinates: Arc<BTreeMap<std::path::PathBuf, MavenCoordinates>>,
    /// The dependency archives on its classpath, as paths of the
    /// [`ClasspathInput`] pool, in the order its build passes them to javac,
    /// which is the order it reads a class two of them hold in (ADR-0571).
    /// When the project model records it, the compilation reads no other
    /// archive of the pool beside its platform and patches (ADR-0702).
    /// `None` when no project model records one, as for a
    /// convention-detected module, so the compilation sees every archive in
    /// the pool.
    pub archives: Option<Arc<[std::path::PathBuf]>>,
    /// The source sets it reads of each Kotlin Multiplatform composite
    /// metadata archive in `archives`, most specific first, as the
    /// [`JarEntry::source_set`] entries of the archive's path. It reads no
    /// other source set of such an archive.
    pub kmp_source_sets: Arc<BTreeMap<std::path::PathBuf, Arc<[SmolStr]>>>,
    /// The compilations whose declarations it sees: the same module's, as
    /// `test` sees `main`, then, for a module whose edges the project model
    /// states, every other module's compilation on its classpath, so `main`
    /// never sees a module only `test` reads. A module the model doesn't
    /// describe sees other modules by the module edges
    /// [`ModuleAssignments`] records.
    pub depends_on: Vec<CompilationId>,
    /// The JDK platform classes it compiles against, as the
    /// [`ClasspathInput`] archive that holds them: `ct.sym` at the release
    /// its `--release` names (ADR-0645), the runtime image of the JDK its
    /// build's toolchain names (REQ-9985), or the workspace's JDK view. It
    /// reads no other compilation's platform. `None` reads every platform
    /// the pool holds, the workspace's first.
    pub platform: Option<PlatformArchive>,
    /// The JDK platform classes Kotlin sources in this compilation compile
    /// against when that differs from `platform`: `ct.sym` at `-Xjdk-release`
    /// when set, else the toolchain JDK's runtime image rather than `javac`'s
    /// `--release` view. `None` shares `platform`.
    pub kotlin_platform: Option<PlatformArchive>,
    /// The archives its `--patch-module` puts into a module, each with the
    /// module it patches, which javac reads before the module's own classes,
    /// so a class they hold replaces the platform's and a package only they
    /// hold is the patched module's (ADR-0645).
    pub patches: Arc<[PatchArchive]>,
    /// The class output location recorded for this compilation.
    pub class_output_dir: ClassOutputDirectory,
}

/// The effective class output location of a compilation.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum ClassOutputDirectory {
    /// The build model does not state the location.
    #[default]
    Unknown,
    /// The compiler has no class output location.
    Absent,
    /// The directory where javac writes classes.
    Present(std::path::PathBuf),
}

impl ClassOutputDirectory {
    /// The known presence of a class output location.
    pub fn presence(&self) -> Option<bool> {
        match self {
            Self::Unknown => None,
            Self::Absent => Some(false),
            Self::Present(_) => Some(true),
        }
    }

    /// The directory, when the compilation records one.
    pub fn as_deref(&self) -> Option<&std::path::Path> {
        match self {
            Self::Present(path) => Some(path.as_path()),
            Self::Unknown | Self::Absent => None,
        }
    }
}

/// Converts a known compiler output option. An omitted option means
/// absence, and an empty operand means the working directory.
impl From<Option<std::path::PathBuf>> for ClassOutputDirectory {
    fn from(path: Option<std::path::PathBuf>) -> Self {
        match path {
            Some(path) if path.as_os_str().is_empty() => Self::Present(".".into()),
            Some(path) => Self::Present(path),
            None => Self::Absent,
        }
    }
}

/// One archive a compilation's `--patch-module <module>=<path>` puts into a
/// module.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct PatchArchive {
    /// The module the archive's classes are patched into.
    pub module: SmolStr,
    /// The archive, as a path of the [`ClasspathInput`] pool.
    pub path: std::path::PathBuf,
}

/// One JDK platform archive of the [`ClasspathInput`] pool, named as its
/// [`JarEntry`] is: `ct.sym` is one file that serves each release, so its
/// path alone doesn't say which view a compilation reads.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct PlatformArchive {
    /// The archive's path.
    pub path: std::path::PathBuf,
    /// The release it is read at, as [`JarEntry::release`] states it.
    pub release: Option<u16>,
}

/// The compilation each workspace file belongs to, and what each
/// compilation compiles against (ADR-0437).
///
/// `vlie_workspace::bootstrap_workspace` fills it from the project model's
/// compilations, derived as `main` and `test` where the sync names none. A
/// file with no entry, such as one only the workspace root's catch-all
/// found, has an unknown compilation and sees the whole classpath and every
/// workspace declaration, as it did before compilations existed.
#[salsa::input]
pub struct FileCompilations {
    #[returns(ref)]
    pub by_file: BTreeMap<FileId, CompilationId>,
    #[returns(ref)]
    pub compilations: BTreeMap<CompilationId, Compilation>,
    /// The JEP 238 view of dependency archives for each compilation.
    #[default]
    #[returns(ref)]
    pub jar_releases: BTreeMap<CompilationId, u16>,
    /// The compilations that compile a module's tests, as the project model
    /// marks them: a test descriptor patches its module where any other
    /// compilation's descriptor overlays it.
    #[default]
    #[returns(ref)]
    pub tests: BTreeSet<CompilationId>,
}

impl FileCompilations {
    /// Returns the compilation `file` belongs to, or `None` if unknown.
    pub fn compilation_of(self, db: &dyn crate::Db, file: FileId) -> Option<CompilationId> {
        self.by_file(db).get(&file).cloned()
    }

    /// Whether `compilation` compiles a module's tests, as the project model
    /// marks it.
    pub fn compiles_tests(self, db: &dyn crate::Db, compilation: &CompilationId) -> bool {
        self.tests(db).contains(compilation)
    }
}

/// Whether the project model assigns this file to a test compilation.
/// Files without a known compilation count as production sources.
pub fn is_test_source(db: &dyn crate::Db, file: FileId) -> bool {
    db.file_compilations().is_some_and(|compilations| {
        compilations
            .compilation_of(db, file)
            .is_some_and(|id| compilations.compiles_tests(db, &id))
    })
}

/// How often the workspace's code uses each symbol, by typed context, for
/// completion ranking (SPC-0300). Every key is a symbol's usage identity
/// (SPC-0270).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct UsageCounts {
    /// Member uses by the receiver's class and the member.
    pub by_receiver: FxHashMap<(SmolStr, SmolStr), u32>,
    /// Uses that fill an argument or a declared local, by the class
    /// expected there and the symbol.
    pub by_expected: FxHashMap<(SmolStr, SmolStr), u32>,
    /// Every use, by symbol.
    pub overall: FxHashMap<SmolStr, u32>,
}

/// The workspace's usage counts, which the language server's background
/// collection sets on the main loop once it finishes, so each completion
/// request reads the counts of its own revision and never waits for them
/// (ADR-0452). Unset until the first collection ends.
#[salsa::input]
pub struct CompletionStats {
    #[returns(ref)]
    pub counts: Arc<UsageCounts>,
}

/// The program that computed an outside diagnostic (ADR-0592).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Producer {
    /// The build's javac, run by `vlie sync`, with the processor whose call
    /// reported the diagnostic, by binary name, when one did. A live
    /// producer that declares the same processor supersedes these entries.
    BuildJavac { processor: Option<SmolStr> },
    /// A diagnostic captured from the build's Kotlin compiler.
    BuildKotlinc,
}

/// Where an outside diagnostic is, and the text it was computed against.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct ExternalPosition {
    pub file: FileId,
    /// One-based line and column in the file's text, as the producer
    /// counts them.
    pub line: u32,
    pub column: u32,
    /// The producer's position as an index into the text's UTF-16 code
    /// units, as javac's is, which locates the place where a tab widens the
    /// column.
    pub offset_utf16: Option<u32>,
    /// The hash of the file's text when the producer read it; a file whose
    /// text hashes otherwise has moved on, and the entry is dropped.
    pub text_hash: vlie_common::ContentHash,
}

/// One diagnostic an outside producer computed (ADR-0592).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct ExternalDiagnostic {
    pub producer: Producer,
    /// The producer's own key, as `compiler.err.proc.messager`.
    pub key: SmolStr,
    /// The producer's level: an error, else a warning.
    pub error: bool,
    /// Its place, or `None` for a diagnostic of a compilation.
    pub position: Option<ExternalPosition>,
    /// The build module whose compilation reported it.
    pub module: Option<SmolStr>,
    /// The producer's message, as it gave it.
    pub message: SmolStr,
    /// The state it was computed from, a sync's `synced_at`.
    pub provenance: SmolStr,
}

/// A class file an annotation processor of the build generated, which
/// javac reads as a root of its next round (ADR-0605).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct GeneratedClassFile {
    /// The build module whose compilation generated it.
    pub module: Option<SmolStr>,
    /// The class's binary name, as the processor gave it to its `Filer`.
    pub name: SmolStr,
    /// The class output directory that holds it, read as a class
    /// directory, its hash the class file's own content hash.
    pub root: JarEntry,
    /// The class file's path under `root`, with `/` separators.
    pub class_path: SmolStr,
}

/// Every outside diagnostic the workspace holds, and the class files the
/// build's processors generated, as the bootstrap read them from the last
/// sync's capture (ADR-0592, ADR-0605).
#[salsa::input]
pub struct ExternalDiagnostics {
    #[returns(ref)]
    pub entries: Arc<[ExternalDiagnostic]>,
    #[returns(ref)]
    pub generated_classes: Arc<[GeneratedClassFile]>,
}

#[salsa::input]
pub struct ClasspathInput {
    #[returns(ref)]
    pub jars: Arc<[JarEntry]>,
}

/// Files whose classpath is incomplete because the workspace-root catch-all
/// owns them or their Maven or Gradle module was detected by convention
/// without a loadable synced model.
///
/// A workspace that does not install this input keeps its unresolved-symbol
/// diagnostics. See `project/specs/SPC-0150-workspace-bootstrap.md`.
#[salsa::input]
pub struct ClasspathCompleteness {
    #[returns(ref)]
    pub incomplete: BTreeSet<FileId>,
}

impl ClasspathCompleteness {
    /// Returns whether unresolved-symbol diagnostics should be suppressed for `file`.
    pub fn is_incomplete(self, db: &dyn crate::Db, file: FileId) -> bool {
        self.incomplete(db).contains(&file)
    }
}

/// The files no module of the project's default build compiles: with a
/// synced model, each file no synced module claims, such as one in a module
/// only an inactive profile lists or a test input under a resources
/// directory (REQ-9760). They stay in the workspace, so navigation finds
/// them, and their Error-severity diagnostics don't count. Composition reads
/// it, so a change re-runs only the composition of the files it names.
#[salsa::input]
pub struct DefaultBuild {
    #[returns(ref)]
    pub unbuilt: BTreeSet<FileId>,
}

impl DefaultBuild {
    /// Whether the default build compiles `file`.
    pub fn builds(self, db: &dyn crate::Db, file: FileId) -> bool {
        !self.unbuilt(db).contains(&file)
    }
}

/// Where javac's module system places a Java file that the build compiles
/// with a module source path or patches into a module (SPC-0160, SPC-0630).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum ModulePlacement {
    /// The file lies in module `name`'s directory `root`, a logical path, on
    /// a module source path, which javac compiles in multi-module mode.
    SourcePath { name: SmolStr, root: SmolStr },
    /// The file is patched into module `name`, as `--patch-module` does, so
    /// it belongs to that module.
    Patch { name: SmolStr },
}

/// The module placement of each Java file the build compiles with a module
/// source path or a patch. A file with no entry is compiled as javac's
/// single-module mode or the class path compiles it: as part of the module
/// whose descriptor its compilation holds, or of the unnamed module.
#[salsa::input]
pub struct ModulePlacements {
    #[returns(ref)]
    pub by_file: BTreeMap<FileId, ModulePlacement>,
}

impl ModulePlacements {
    /// Returns where `file` is placed, or `None` when no placement is
    /// recorded for it.
    pub fn placement_of(self, db: &dyn crate::Db, file: FileId) -> Option<ModulePlacement> {
        self.by_file(db).get(&file).cloned()
    }
}

/// Each build module's source path, the directories javac reads a class's
/// source from on demand, that of each compilation whose own javac
/// arguments give it another, and the files read from it alone (ADR-0570). A
/// source path file is in the workspace, so it resolves as a type, but no
/// compilation compiles it.
#[salsa::input]
pub struct SourcePaths {
    /// The source path entries of each build module given one, as logical
    /// paths; an empty list is a source path given an empty value.
    #[returns(ref)]
    pub by_module: BTreeMap<SmolStr, Vec<SmolStr>>,
    /// The source path of a file or compilation no build module owns, `None`
    /// when none is given.
    #[returns(ref)]
    pub default: Option<Vec<SmolStr>>,
    /// The files that lie on a source path and under no compiled source root.
    #[returns(ref)]
    pub files: BTreeSet<FileId>,
    /// The source path of each compilation whose own javac arguments give it
    /// another than its module's, `None` when they give it none: a Maven
    /// execution that compiles the module descriptor passes the `-sourcepath`
    /// the default compilation doesn't.
    #[default]
    #[returns(ref)]
    pub by_compilation: BTreeMap<CompilationId, Option<Vec<SmolStr>>>,
}

impl SourcePaths {
    /// The source path entries `file` compiles with: those of its
    /// compilation, through [`FileCompilations`], or, when no compilation
    /// compiles it, those of the build module [`ModuleAssignments`] gives it,
    /// or the default when it gives none. `None` when it has none.
    pub fn entries_of(self, db: &dyn crate::Db, file: FileId) -> Option<Vec<SmolStr>> {
        if let Some(id) = db
            .file_compilations()
            .and_then(|fc| fc.compilation_of(db, file))
        {
            return self.entries_of_compilation(db, &id).map(<[_]>::to_vec);
        }
        match db
            .module_assignments()
            .and_then(|assignments| assignments.module_of(db, file))
        {
            Some(module) => self.by_module(db).get(&module).cloned(),
            None => self.default(db).clone(),
        }
    }

    /// The source path entries `compilation` compiles with: its own, else its
    /// build module's, or the default when [`ModuleAssignments`] has no such
    /// module. `None` when it has none, as a compilation of a build module
    /// given no source path does.
    pub fn entries_of_compilation<'db>(
        self,
        db: &'db dyn crate::Db,
        compilation: &CompilationId,
    ) -> Option<&'db [SmolStr]> {
        match self.by_compilation(db).get(compilation) {
            Some(own) => own.as_deref(),
            None => match self.by_module(db).get(&compilation.module) {
                Some(module) => Some(module),
                None => self.default(db).as_deref().filter(|_| {
                    !db.module_assignments()
                        .is_some_and(|model| model.has_module(db, &compilation.module))
                }),
            },
        }
    }
}

/// Whether `file` was read from a source path and is compiled by no
/// compilation (ADR-0570).
pub fn is_source_path_file(db: &dyn crate::Db, file: FileId) -> bool {
    db.source_paths()
        .is_some_and(|paths| paths.files(db).contains(&file))
}

/// The javac options of each build module, read from the javac arguments the
/// project model records for it (ADR-0535), and of each compilation whose
/// compile task the model records arguments of its own for (ADR-0615). A
/// file of no build module, or of one with no entry, compiles with `default`.
#[salsa::input]
pub struct CompilerOptions {
    #[returns(ref)]
    pub by_module: BTreeMap<SmolStr, Arc<crate::JavacOptions>>,
    /// The options of each compilation the model gives javac arguments of
    /// its own, as a Gradle source set's compile task passes them: a test
    /// task passes no `--module-path` where its `main` task passes one.
    #[returns(ref)]
    pub by_compilation: BTreeMap<CompilationId, Arc<crate::JavacOptions>>,
    #[returns(ref)]
    pub default: Arc<crate::JavacOptions>,
    /// The build descriptor that states each build module's options, its
    /// `pom.xml`, Gradle build file or `.vlie/project.json`, which a
    /// compilation-level diagnostic is shown on (ADR-0545).
    #[returns(ref)]
    pub descriptors: BTreeMap<SmolStr, std::path::PathBuf>,
    /// Each archive or class directory a processor path of these options
    /// names that existed when the workspace was read, with its fingerprint,
    /// where javac loads processors and plugins from in place of the class
    /// path (ADR-0622). No class view reads them, because javac compiles
    /// nothing against a processor path.
    #[returns(ref)]
    pub processor_archives: Arc<[crate::JarEntry]>,
    /// Synced build compilations whose compiler JDK is unknown.
    #[default]
    #[returns(ref)]
    pub unpinned_compilations: BTreeSet<CompilationId>,
    /// Synced modules without a compilation or a known compiler JDK.
    #[default]
    #[returns(ref)]
    pub unpinned_modules: BTreeSet<SmolStr>,
    /// Original model module IDs for root-qualified keys introduced when
    /// multiple workspace roots declare colliding module IDs (`REQ-9907`).
    #[default]
    #[returns(ref)]
    pub module_names: BTreeMap<SmolStr, SmolStr>,
}

impl CompilerOptions {
    /// Returns the original project-model module ID for a compilation module
    /// key, unwrapping any multi-root disambiguation prefix.
    pub fn model_module_id<'a>(self, db: &'a dyn crate::Db, key: &'a str) -> &'a str {
        self.module_names(db).get(key).map_or(key, SmolStr::as_str)
    }
    /// The archives of the processor path `javac` gives, in its order, or
    /// `None` when it gives none or names an entry no archive was read
    /// from: an entry the build itself makes, such as another project's
    /// processor, may exist when javac runs and not when Vlie reads it.
    pub fn processor_path_archives(
        self,
        db: &dyn crate::Db,
        javac: &crate::JavacOptions,
    ) -> Option<Vec<crate::JarEntry>> {
        let archives = self.processor_archives(db);
        javac
            .processor_path
            .as_ref()?
            .iter()
            .map(|path| archives.iter().find(|a| a.path == *path).cloned())
            .collect()
    }

    /// The options `file` compiles with: its compilation's own, through
    /// [`FileCompilations`], else those of the build module
    /// [`ModuleAssignments`] gives it.
    pub fn of_file(self, db: &dyn crate::Db, file: FileId) -> Arc<crate::JavacOptions> {
        if let Some(own) = db
            .file_compilations()
            .and_then(|fc| fc.compilation_of(db, file))
            .and_then(|id| self.by_compilation(db).get(&id).cloned())
        {
            return own;
        }
        db.module_assignments()
            .and_then(|assignments| assignments.module_of(db, file))
            .and_then(|module| self.by_module(db).get(&module).cloned())
            .unwrap_or_else(|| Arc::clone(self.default(db)))
    }
}

/// One configuration file an extension's manifest names, such as a
/// `lombok.config`, as the bootstrap read it (ADR-0687).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct ExtensionConfigFile {
    /// The logical path of the directory holding it, in the form
    /// [`SourceFile::path`] uses.
    pub dir: SmolStr,
    /// Its file name, which an extension's manifest names.
    pub name: SmolStr,
    pub text: Arc<str>,
    /// The paths, as [`ExtensionConfigFile::path`] gives them, of the files
    /// its import lines name, in the order written (ADR-0688).
    pub imports: Box<[SmolStr]>,
}

impl ExtensionConfigFile {
    /// The file's logical path, `dir/name`; for an entry of an archive,
    /// `archive!/entry`.
    pub fn path(&self) -> SmolStr {
        if self.dir.is_empty() {
            self.name.clone()
        } else {
            smol_str::format_smolstr!("{}/{}", self.dir, self.name)
        }
    }
}

/// Every configuration file the loaded extensions name under the project
/// root, and every file their import lines name (ADR-0687, ADR-0688,
/// REQ-1484, REQ-1498). `vlie_def::extension_config` gives each file the
/// ones on its directory's path, so an edit reruns only the files whose
/// list it changes.
#[salsa::input]
pub struct ExtensionConfigFiles {
    /// The project root's logical path; a file's directories are read up
    /// to it.
    #[returns(ref)]
    pub root: SmolStr,
    #[returns(ref)]
    pub files: Arc<[ExtensionConfigFile]>,
    /// The files an import line names, by [`ExtensionConfigFile::path`].
    #[returns(ref)]
    pub imported: Arc<[ExtensionConfigFile]>,
}

/// The javac options `file` compiles with, the defaults when the database
/// holds none (ADR-0535).
pub fn javac_options_of(db: &dyn crate::Db, file: FileId) -> Arc<crate::JavacOptions> {
    db.compiler_options()
        .map(|options| options.of_file(db, file))
        .unwrap_or_default()
}

/// The compact profile `file` compiles under, when `-profile` names one and
/// the compilation's language level is 8 or lower: javac rejects `-profile`
/// with a later target (`Arguments.validate`), so it limits nothing there
/// (ADR-0549).
pub fn compact_profile_of(db: &dyn crate::Db, file: FileId) -> Option<crate::Profile> {
    let profile = javac_options_of(db, file).profile?;
    (crate::resolve_target_versions(db, file).java.0 <= 8).then_some(profile)
}

/// Singleton Salsa input registering all source files in the workspace.
///
/// Set via `Db::set_workspace` after populating files. Used by
/// `workspace_type_index` to build the cross-file package/type lookup table.
///
/// `files` is in discovery order, module by module and root by root, and is
/// the same on every run over an unchanged tree. Where two files declare the
/// same type, the earlier one wins.
#[salsa::input]
pub struct Workspace {
    #[returns(ref)]
    pub files: Arc<[vlie_common::FileId]>,
    /// The files a byte-identical copy elsewhere in the workspace was left
    /// out for (REQ-7029), which no query reads: a disk change to one may
    /// bring its copy back, so the workspace's membership is discovered
    /// again.
    #[default]
    #[returns(ref)]
    pub copy_keepers: BTreeSet<vlie_common::FileId>,
}

/// One classpath archive: a jar, a class directory, the JDK runtime image or
/// the JDK's `lib/ct.sym`.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct JarEntry {
    pub path: std::path::PathBuf,
    pub hash: [u8; 16],
    /// The Java release the archive is read at, as `javac --release` reads
    /// it: `ct.sym` serves that release's API. `None` reads the archive as
    /// it is.
    pub release: Option<u16>,
    /// The archive of the classes' sources, where the build model names one,
    /// as Gradle does for a cached dependency whose sources sit in another
    /// directory. Library content reads it first (ADR-0448).
    pub sources: Option<std::path::PathBuf>,
    /// Whether the archive is a JDK's platform classes: its runtime image,
    /// its `ct.sym`, a JDK 8 `rt.jar` or a boot JAR beside one. It is decided
    /// once, when the entry is made, so a query reads it from the input and
    /// never from the file system.
    pub jdk_platform: bool,
    /// The source set of a Kotlin Multiplatform composite metadata archive
    /// the entry reads: such an archive holds one klib per source set, and
    /// the pool holds one entry per source set, of which each compilation
    /// reads those [`Compilation::kmp_source_sets`] names. `None` reads the
    /// archive whole.
    pub source_set: Option<SmolStr>,
}

impl JarEntry {
    /// An archive read as it is.
    pub fn new(path: std::path::PathBuf, hash: [u8; 16]) -> Self {
        let jdk_platform = is_jdk_platform(&path);
        Self {
            path,
            hash,
            release: None,
            sources: None,
            jdk_platform,
            source_set: None,
        }
    }

    /// A boot JAR JDK 8 keeps beside its `rt.jar`, such as `jce.jar`, which
    /// holds platform classes though its name doesn't say so. The bootstrap
    /// that found the `rt.jar` makes it, as only it knows which JDK the
    /// archive belongs to.
    pub fn jdk_companion(path: std::path::PathBuf, hash: [u8; 16]) -> Self {
        Self {
            jdk_platform: true,
            ..Self::new(path, hash)
        }
    }

    /// An archive read at Java release `release`.
    pub fn at_release(path: std::path::PathBuf, hash: [u8; 16], release: u16) -> Self {
        Self {
            release: Some(release),
            ..Self::new(path, hash)
        }
    }

    /// Source set `source_set` of the composite metadata archive at `path`.
    pub fn source_set_of(path: std::path::PathBuf, hash: [u8; 16], source_set: SmolStr) -> Self {
        Self {
            source_set: Some(source_set),
            ..Self::new(path, hash)
        }
    }

    /// This archive, with its sources in the archive at `sources`.
    pub fn with_sources(self, sources: Option<std::path::PathBuf>) -> Self {
        Self { sources, ..self }
    }

    /// The interned identity the stub queries key on.
    pub fn jar_id<'db>(&self, db: &'db dyn crate::Db) -> crate::JarId<'db> {
        crate::JarId::new(
            db,
            smol_str::SmolStr::new(self.path.to_string_lossy()),
            self.hash,
            self.release,
            self.source_set.clone(),
        )
    }
}

/// Whether the archive at `path` is a JDK's platform classes by its name
/// alone: its runtime image (`lib/modules`), its `lib/ct.sym` or a JDK 8
/// `rt.jar`. A boot JAR beside `rt.jar` has a name too common to judge, so
/// [`JarEntry::jdk_companion`] marks it.
fn is_jdk_platform(path: &std::path::Path) -> bool {
    path.file_name()
        .and_then(|n| n.to_str())
        .is_some_and(|n| matches!(n, "modules" | "ct.sym" | "rt.jar"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[salsa::tracked(returns(copy))]
    fn path_for_trace_only(db: &dyn crate::Db, file: SourceFile) -> usize {
        let _path = file.trace_path(db);
        file.content(db).len()
    }

    #[test]
    fn tracing_path_does_not_add_a_query_dependency() {
        use salsa::Setter as _;
        let logs = Arc::new(parking_lot::Mutex::new(Some(Vec::new())));
        let mut db = crate::TestDb::with_logs(Arc::clone(&logs));
        let (file, _) = db.add_file_at("A.java", "class A {}", Language::Java);
        let length = path_for_trace_only(db.db(), file);
        assert_eq!(file.trace_path(db.db()), "A.java");
        file.set_path(db.db_mut()).to("Moved.java".into());
        assert_eq!(file.trace_path(db.db()), "Moved.java");
        *logs.lock() = Some(Vec::new());
        assert_eq!(path_for_trace_only(db.db(), file), length);
        assert!(logs.lock().as_ref().unwrap().is_empty());
    }

    /// A file reads the source path of its compilation, which is its own,
    /// else its build module's. The default belongs to what no build module
    /// owns, so a build module given no source path has none, also when a
    /// default exists.
    #[test]
    fn a_compilation_of_no_build_module_reads_the_default_source_path() {
        let mut db = crate::TestDb::new();
        let compilation = |module: &str| CompilationId {
            module: module.into(),
            name: "main".into(),
        };
        let cases = [
            ("Own.java", ":own", Some("own")),
            ("Absent.java", ":absent", None),
            ("Module.java", ":module", Some("module")),
            ("Bare.java", ":bare", None),
            ("Unowned.java", ":unowned", Some("default")),
        ]
        .map(|(name, module, expected)| {
            let (_, file) = db.add_file_at(name, "", Language::Java);
            (file, module, expected)
        });
        let (_, loose) = db.add_file_at("Loose.java", "", Language::Java);
        let entries = |name: &str| vec![SmolStr::new(name)];

        let assigned = cases
            .iter()
            .filter(|(_, module, _)| *module != ":unowned")
            .map(|&(file, module, _)| (file, module.into()))
            .collect();
        let assignments = ModuleAssignments::new(
            db.db(),
            assigned,
            BTreeMap::from([(":dependent".into(), Vec::new())]),
        );
        db.db_mut().set_module_assignments(assignments);
        let compilations = FileCompilations::new(
            db.db(),
            cases
                .iter()
                .map(|&(file, module, _)| (file, compilation(module)))
                .collect(),
            BTreeMap::new(),
        );
        db.db_mut().set_file_compilations(compilations);
        let modules = [":own", ":absent", ":module"];
        let paths = SourcePaths::builder(
            modules.map(|m| (m.into(), entries("module"))).into(),
            Some(entries("default")),
            BTreeSet::new(),
        )
        .by_compilation(BTreeMap::from([
            (compilation(":own"), Some(entries("own"))),
            (compilation(":absent"), None),
        ]))
        .new(db.db());

        let db = db.db();
        for (file, module, expected) in cases {
            let expected = expected.map(entries);
            assert_eq!(paths.entries_of(db, file), expected, "{module}");
            assert_eq!(
                paths.entries_of_compilation(db, &compilation(module)),
                expected.as_deref(),
                "{module}"
            );
        }
        assert_eq!(paths.entries_of(db, loose), Some(entries("default")));
        assert_eq!(
            paths.entries_of_compilation(db, &compilation(":dependent")),
            None
        );
    }

    #[test]
    fn a_jdk_archive_is_marked_platform_when_made() {
        for path in [
            "/usr/lib/jvm/java/lib/modules",
            "/usr/lib/jvm/java/lib/ct.sym",
            "/usr/lib/jvm/java/jre/lib/rt.jar",
        ] {
            assert!(JarEntry::new(path.into(), [0; 16]).jdk_platform, "{path}");
        }
        let library = "/home/user/.m2/repository/org/cactoos/cactoos-matchers-0.25.jar";
        assert!(!JarEntry::at_release(library.into(), [0; 16], 17).jdk_platform);
    }

    /// A JDK 8 boot JAR is platform only where the bootstrap marks it, so a
    /// library named `resources.jar` stays a library wherever it sits.
    #[test]
    fn a_boot_jar_is_platform_only_when_marked() {
        for name in ["jce.jar", "jsse.jar", "charsets.jar", "resources.jar"] {
            let path = std::path::Path::new("/usr/lib/jvm/java-8/jre/lib").join(name);
            assert!(
                JarEntry::jdk_companion(path.clone(), [0; 16]).jdk_platform,
                "{name}"
            );
            assert!(!JarEntry::new(path, [0; 16]).jdk_platform, "{name}");
        }
    }

    #[test]
    fn jar_entry_new() {
        let path = std::path::PathBuf::from("/path/to/jar.jar");
        let hash = [1u8; 16];
        let entry = JarEntry::new(path.clone(), hash);

        assert_eq!(entry.path, path);
        assert_eq!(entry.hash, hash);
    }

    /// REQ-6227: a code whose level a Kotlin feature turns into an error is
    /// fixed there, whatever the configuration says.
    #[test]
    fn a_configured_state_follows_the_level_at_its_versions() {
        let db = crate::VlieDatabase::new();
        let kind = vlie_common::DiagnosticKind::KWrappedLhsInAssignment;
        let config = DiagnosticsConfig::builder(
            BTreeSet::from([kind.code().to_owned()]),
            BTreeSet::new(),
            BTreeMap::new(),
            BTreeMap::new(),
            true,
            None,
            None,
        )
        .new(&db);
        let before = vlie_common::TargetVersions::default();
        let after = vlie_common::TargetVersions {
            kotlin_features: vlie_common::KotlinFeatures::from_compiler_args(&[
                "-XXLanguage:+ForbidParenthesizedLhsInAssignments",
            ]),
            ..before
        };
        assert_eq!(
            crate::configured_state(&db, config, kind, &before),
            vlie_common::SeverityDecision {
                level: None,
                tier: vlie_common::DecidingTier::Rule,
            }
        );
        assert_eq!(
            crate::configured_state(&db, config, kind, &after),
            vlie_common::SeverityDecision {
                level: Some(Severity::Error),
                tier: vlie_common::DecidingTier::Fixed,
            }
        );
    }

    /// The check for a configurable diagnostic runs in a generated file only
    /// where `[lint].generated` is on, and the answer follows the setting on a
    /// warm database; a diagnostic that isn't configurable runs in every file.
    #[test]
    fn generated_files_run_configurable_checks_only_when_the_setting_is_on() {
        use salsa::Setter as _;
        use vlie_common::DiagnosticKind;
        let mut db = crate::VlieDatabase::new();
        let mut add = |id: u32, path: &str| {
            let id = FileId::new(id);
            let file = SourceFile::new(
                &db,
                id,
                crate::SourceText::from("class A {}"),
                ContentHash::of("class A {}"),
                Language::Java,
                path.into(),
            );
            db.insert_file(id, file);
            id
        };
        let written = add(0, "src/main/java/A.java");
        let conventional = add(1, "target/generated-sources/annotations/A.java");
        let declared = add(2, "gen/java/A.java");
        db.set_module_assignments(
            ModuleAssignments::builder(BTreeMap::new(), BTreeMap::new())
                .generated_roots(BTreeSet::from([SmolStr::new("gen/java")]))
                .new(&db),
        );
        let config = DiagnosticsConfig::builder(
            BTreeSet::new(),
            BTreeSet::new(),
            BTreeMap::new(),
            BTreeMap::new(),
            true,
            None,
            None,
        )
        .new(&db);
        db.set_diagnostics_config(config);

        let lint = DiagnosticKind::UnusedImport;
        let hard = DiagnosticKind::TypeMismatch;
        let runs = |db: &crate::VlieDatabase, kind, file| crate::check_enabled(db, file, kind);
        for file in [conventional, declared] {
            assert!(!runs(&db, lint, file), "{file:?} is generated");
            assert!(runs(&db, hard, file), "a hard error is reported there");
        }
        assert!(runs(&db, lint, written));

        config.set_lint_generated(&mut db).to(true);
        for file in [written, conventional, declared] {
            assert!(runs(&db, lint, file), "{file:?} with the setting on");
        }
        config.set_lint_generated(&mut db).to(false);
        assert!(!runs(&db, lint, conventional));

        // A change to the declared roots changes the memoized answer.
        let assignments = db.module_assignments().unwrap();
        assignments
            .set_generated_roots(&mut db)
            .to(BTreeSet::from([SmolStr::new("src/main/java")]));
        assert!(!runs(&db, lint, written));
        assert!(runs(&db, lint, declared));
    }

    /// The conventional generated-source directories are matched below the
    /// workspace root, so a checkout under one of them is hand-written.
    #[test]
    fn generated_directories_are_matched_below_the_workspace_root() {
        use salsa::Setter as _;
        let mut db = crate::VlieDatabase::new();
        let mut add = |id: u32, path: &str| {
            let id = FileId::new(id);
            let file = SourceFile::new(
                &db,
                id,
                crate::SourceText::from("class A {}"),
                ContentHash::of("class A {}"),
                Language::Java,
                path.into(),
            );
            db.insert_file(id, file);
            file
        };
        let written = add(0, "/x/build/generated/proj/src/A.java");
        let generated = add(1, "/x/build/generated/proj/build/generated/A.java");
        db.set_module_assignments(ModuleAssignments::new(
            &db,
            BTreeMap::new(),
            BTreeMap::new(),
        ));
        assert!(crate::is_generated(&db, written), "no root is known yet");

        let assignments = db.module_assignments().unwrap();
        assignments
            .set_workspace_roots(&mut db)
            .to(BTreeSet::from([SmolStr::new("/x/build/generated/proj")]));
        assert!(!crate::is_generated(&db, written));
        assert!(crate::is_generated(&db, generated));
        assert!(!crate::is_generated_path(
            &db,
            "/x/build/generated/proj/src/N.java"
        ));
        assert!(crate::is_generated_path(
            &db,
            "/x/build/generated/proj/build/generated/N.java"
        ));
    }

    #[test]
    fn enable_all_turns_every_configurable_check_on_over_a_restrictive_config() {
        use salsa::Setter as _;
        let mut db = crate::VlieDatabase::new();
        let id = FileId::new(0);
        let generated = SourceFile::new(
            &db,
            id,
            crate::SourceText::from("class A {}"),
            ContentHash::of("class A {}"),
            Language::Java,
            "target/generated-sources/annotations/A.java".into(),
        );
        db.insert_file(id, generated);
        let configurable = || {
            vlie_common::DiagnosticKind::ALL
                .iter()
                .copied()
                .filter(|kind| kind.configurable())
        };
        let first = configurable().next().map(|kind| kind.code().to_string());
        let kept = configurable().nth(1).map(|kind| kind.code().to_string());
        let (Some(first), Some(kept)) = (first, kept) else {
            panic!("two configurable kinds");
        };
        let config = DiagnosticsConfig::new(
            &db,
            BTreeSet::from([first]),
            configurable().map(|kind| kind.category()).collect(),
            BTreeMap::from([(kept.clone(), Severity::Hint)]),
            BTreeMap::new(),
            false,
            None,
            Some(Severity::Error),
        );
        db.set_diagnostics_config(config);
        config.set_lint_generated(&mut db).to(false);

        config.enable_all(&mut db);

        for kind in configurable() {
            assert!(crate::check_enabled(&db, id, kind), "{}", kind.code());
        }
        assert!(configurable().any(|kind| kind.javac_lint().is_some()));
        assert_eq!(
            config.severity_overrides(&db).get(&kept),
            Some(&Severity::Hint)
        );
    }

    #[test]
    fn diagnostics_config_resolve_severity_defaults() {
        let db = crate::VlieDatabase::new();
        let config = DiagnosticsConfig::new(
            &db,
            BTreeSet::new(),
            BTreeSet::new(),
            BTreeMap::new(),
            BTreeMap::new(),
            true,
            None,
            None,
        );
        let kind = vlie_common::DiagnosticKind::TypeMismatch;
        let resolved = config.resolve_severity(&db, kind, kind.default_severity());
        assert_eq!(resolved, Some(Severity::Error));
    }

    /// A configurable (non-`E`-coded) diagnostic can be disabled by category;
    /// `TypeMismatch` is used in [`diagnostics_config_resolve_severity_defaults`]
    /// above precisely because it is *not* configurable (a hard compiler
    /// error) — this test needs a code that actually is.
    #[test]
    fn diagnostics_config_resolve_severity_disabled_category() {
        let db = crate::VlieDatabase::new();
        let mut disabled_categories = BTreeSet::new();
        disabled_categories.insert(Category::Nullability);
        let config = DiagnosticsConfig::new(
            &db,
            BTreeSet::new(),
            disabled_categories,
            BTreeMap::new(),
            BTreeMap::new(),
            true,
            None,
            None,
        );
        let kind = vlie_common::DiagnosticKind::KNullableTypeMultiple;
        let resolved = config.resolve_severity(&db, kind, kind.default_severity());
        assert_eq!(resolved, None);
    }

    #[test]
    fn diagnostics_config_resolve_severity_global_disable() {
        let db = crate::VlieDatabase::new();
        let config = DiagnosticsConfig::new(
            &db,
            BTreeSet::new(),
            BTreeSet::new(),
            BTreeMap::new(),
            BTreeMap::new(),
            false,
            None,
            None,
        );
        let kind = vlie_common::DiagnosticKind::KPlatformTypeCoercion;
        let resolved = config.resolve_severity(&db, kind, kind.default_severity());
        assert_eq!(resolved, None);
    }

    #[test]
    fn diagnostics_config_resolve_severity_global_default_severity() {
        let db = crate::VlieDatabase::new();
        let config = DiagnosticsConfig::new(
            &db,
            BTreeSet::new(),
            BTreeSet::new(),
            BTreeMap::new(),
            BTreeMap::new(),
            true,
            Some(Severity::Hint),
            None,
        );
        let kind = vlie_common::DiagnosticKind::KNullableTypeMultiple;
        let resolved = config.resolve_severity(&db, kind, kind.default_severity());
        assert_eq!(resolved, Some(Severity::Hint));
    }

    #[test]
    fn persisted_and_shared_content_equality_and_guards() {
        struct DummyReader(bool);
        impl PersistedReader for DummyReader {
            fn read_bytes(&self, _: &str, _: &[u8], _: &mut dyn FnMut(&[u8]) -> bool) -> bool {
                false
            }
            fn identity(&self, _: &str, _: Option<&CompilationId>) -> [u8; 16] {
                [0; 16]
            }
            fn is_corrupt(&self) -> bool {
                self.0
            }
        }
        struct DummyArtifacts;
        impl SharedArtifacts for DummyArtifacts {
            fn item_tree(&self) -> Option<Arc<dyn std::any::Any + Send + Sync>> {
                None
            }
            fn set_item_tree(&self, _: Arc<dyn std::any::Any + Send + Sync>) {}
            fn word_filter(&self) -> Option<Arc<dyn std::any::Any + Send + Sync>> {
                None
            }
            fn set_word_filter(&self, _: Arc<dyn std::any::Any + Send + Sync>) {}
        }

        let hash = ContentHash::of("class A {}");
        let r1: Arc<dyn PersistedReader> = Arc::new(DummyReader(false));
        let r2: Arc<dyn PersistedReader> = Arc::new(DummyReader(false));
        let corrupt: Arc<dyn PersistedReader> = Arc::new(DummyReader(true));

        let p1 = Persisted {
            content_hash: hash,
            tables_mask: 0b01,
            reader: Arc::clone(&r1),
        };
        let p1_same = Persisted {
            content_hash: hash,
            tables_mask: 0b01,
            reader: r1,
        };
        let p2_diff_reader = Persisted {
            content_hash: hash,
            tables_mask: 0b01,
            reader: r2,
        };
        let p_corrupt = Persisted {
            content_hash: hash,
            tables_mask: 0b01,
            reader: corrupt,
        };
        assert_eq!(p1, p1_same);
        assert_ne!(p1, p2_diff_reader);
        assert!(p1.has_table(0b01));
        assert!(!p1.has_table(0b10));
        assert!(!p_corrupt.has_table(0b01));

        let a1: Arc<dyn SharedArtifacts> = Arc::new(DummyArtifacts);
        let a2: Arc<dyn SharedArtifacts> = Arc::new(DummyArtifacts);
        let s1 = SharedContent {
            content_hash: hash,
            language: Language::Java,
            artifacts: Arc::clone(&a1),
        };
        let s1_same = SharedContent {
            content_hash: hash,
            language: Language::Java,
            artifacts: a1,
        };
        let s2_diff_arc = SharedContent {
            content_hash: hash,
            language: Language::Java,
            artifacts: a2,
        };
        assert_eq!(s1, s1_same);
        assert_ne!(s1, s2_diff_arc);
        assert!(s1.matching(hash, Language::Java).is_some());
        assert!(s1.matching(ContentHash::UNKNOWN, Language::Java).is_none());
        assert!(s1.matching(hash, Language::Kotlin).is_none());
    }

    #[test]
    fn class_output_directory_and_helper_queries() {
        use std::path::{Path, PathBuf};

        assert_eq!(ClassOutputDirectory::Unknown.presence(), None);
        assert_eq!(ClassOutputDirectory::Absent.presence(), Some(false));
        assert_eq!(
            ClassOutputDirectory::from(None),
            ClassOutputDirectory::Absent
        );
        assert_eq!(
            ClassOutputDirectory::from(Some(PathBuf::new())).as_deref(),
            Some(Path::new("."))
        );
        let present = ClassOutputDirectory::from(Some(PathBuf::from("out")));
        assert_eq!(present.presence(), Some(true));
        assert_eq!(present.as_deref(), Some(Path::new("out")));

        let mut db = crate::TestDb::new();
        let (_, f_main) = db.add_java("class M {}");
        let (_, f_test) = db.add_java("class T {}");
        let main_id = CompilationId {
            module: "m".into(),
            name: "main".into(),
        };
        let test_id = CompilationId {
            module: "m".into(),
            name: "test".into(),
        };
        let fc = FileCompilations::builder(
            BTreeMap::from([(f_main, main_id.clone()), (f_test, test_id.clone())]),
            BTreeMap::new(),
        )
        .tests(BTreeSet::from([test_id.clone()]))
        .new(db.db());
        db.db_mut().set_file_compilations(fc);
        assert!(!is_test_source(db.db(), f_main));
        assert!(is_test_source(db.db(), f_test));

        let sp = SourcePaths::new(db.db(), BTreeMap::new(), None, BTreeSet::from([f_test]));
        db.db_mut().set_source_paths(sp);
        assert!(!is_source_path_file(db.db(), f_main));
        assert!(is_source_path_file(db.db(), f_test));

        // compact_profile_of applies only at Java <= 8.
        let jar = JarEntry::new(PathBuf::from("/proc.jar"), [2; 16])
            .with_sources(Some(PathBuf::from("/proc-sources.jar")));
        assert_eq!(jar.sources.as_deref(), Some(Path::new("/proc-sources.jar")));
        let kmp_jar = JarEntry::source_set_of(PathBuf::from("/k.jar"), [3; 16], "commonMain".into());
        assert_eq!(
            kmp_jar.jar_id(db.db()).source_set(db.db()).as_deref(),
            Some("commonMain")
        );

        let javac_with_profile = Arc::new(crate::JavacOptions::parse(&[
            "-profile".into(),
            "compact1".into(),
            "-processorpath".into(),
            "/proc.jar".into(),
        ]));
        let co = CompilerOptions::new(
            db.db(),
            BTreeMap::new(),
            BTreeMap::from([(main_id, Arc::clone(&javac_with_profile))]),
            Arc::default(),
            BTreeMap::new(),
            Arc::from([jar]),
        );
        db.db_mut().set_compiler_options(co);
        assert_eq!(
            co.processor_path_archives(db.db(), &javac_with_profile)
                .map(|v| v.len()),
            Some(1)
        );
        // Default target is latest (> 8), so compact_profile_of is None.
        assert_eq!(compact_profile_of(db.db(), f_main), None);
        let lv8 = LanguageVersions::new(
            db.db(),
            BTreeMap::from([(
                f_main,
                TargetVersions {
                    java: vlie_common::JavaVersion(8),
                    ..Default::default()
                },
            )]),
            TargetVersions::default(),
        );
        db.db_mut().set_language_versions(lv8);
        assert_eq!(
            compact_profile_of(db.db(), f_main),
            Some(crate::Profile::Compact1)
        );

        let ext_cfg = ExtensionConfigFile {
            dir: SmolStr::new("sub"),
            name: SmolStr::new("lombok.config"),
            text: Arc::from(""),
            imports: Box::new([]),
        };
        assert_eq!(ext_cfg.path(), "sub/lombok.config");
        let root_cfg = ExtensionConfigFile {
            dir: SmolStr::default(),
            name: SmolStr::new("lombok.config"),
            text: Arc::from(""),
            imports: Box::new([]),
        };
        assert_eq!(root_cfg.path(), "lombok.config");

        let cc = ClasspathCompleteness::new(db.db(), BTreeSet::from([f_test]));
        assert!(!cc.is_incomplete(db.db(), f_main));
        assert!(cc.is_incomplete(db.db(), f_test));

        let def_build = DefaultBuild::new(db.db(), BTreeSet::from([f_test]));
        assert!(def_build.builds(db.db(), f_main));
        assert!(!def_build.builds(db.db(), f_test));

        let placement = ModulePlacement::Patch {
            name: SmolStr::new("java.base"),
        };
        let mp = ModulePlacements::new(db.db(), BTreeMap::from([(f_main, placement.clone())]));
        assert_eq!(mp.placement_of(db.db(), f_main), Some(placement));
        assert_eq!(mp.placement_of(db.db(), f_test), None);
    }
}
