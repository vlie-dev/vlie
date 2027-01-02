// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Shared in-memory test substitutes and contract tests for Vlie
//! outside-system ports.

#[cfg(test)]
use vlie_test_support as _;

use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use parking_lot::Mutex;
use rustc_hash::{FxHashMap, FxHashSet};
use vlie_binary_archives::jimage::{Stamp, StampSource};
use vlie_compiler_options::PathProbe;
use vlie_core::{ContentHash, ProcessOutput, ProcessRequest, ProcessRunner};
use vlie_extension_abi::{
    CallError, ClassDecl, ExtensionHost, ExtensionInfo, PluginFailure, PluginOutput,
};
use vlie_release_check::{Clock, ReleaseTransport};
use vlie_salsa::{CompilationId, PersistedReader, TextLoad, TextLoader};

pub use vlie_salsa::TestDb;

mod library_ports;
pub use library_ports::{
    ControlledPrefetchExecutor, CountingClasspathIo, MemorySharedArtifacts, ScriptedStampSource,
};

#[cfg(feature = "script")]
mod script;
#[cfg(feature = "script")]
pub use script::MemoryScriptAnalysis;

/// In-memory expression-walk substitutes and test inputs.
#[cfg(feature = "inference")]
pub mod inference;
#[cfg(feature = "inference")]
pub use inference::InferenceWalk;

/// In-memory [`TextLoader`] substitute that serves a pre-seeded file text and
/// counts how many times it was loaded.
#[derive(Default)]
pub struct MemoryTextLoader {
    file: Mutex<Option<(Arc<str>, ContentHash)>>,
    loads: AtomicU64,
}

impl MemoryTextLoader {
    /// Creates a loader holding `text` (with its content hash computed automatically).
    pub fn with_text(text: impl Into<Arc<str>>) -> (Self, ContentHash) {
        let text: Arc<str> = text.into();
        let hash = ContentHash::of(&text);
        let loader = Self {
            file: Mutex::new(Some((text, hash))),
            loads: AtomicU64::new(0),
        };
        (loader, hash)
    }

    /// Creates a loader representing a deleted file.
    pub fn missing() -> Self {
        Self::default()
    }

    /// Number of times [`TextLoader::load`] has been invoked.
    pub fn load_count(&self) -> u64 {
        self.loads.load(Ordering::Acquire)
    }
}

impl TextLoader for MemoryTextLoader {
    fn load(&self, expected_hash: ContentHash) -> TextLoad {
        self.loads.fetch_add(1, Ordering::AcqRel);
        let guard = self.file.lock();
        let Some((text, hash)) = guard.as_ref() else {
            return TextLoad::Deleted;
        };
        if *hash != expected_hash {
            return TextLoad::HashMismatch { actual: *hash };
        }
        TextLoad::Loaded {
            content: Arc::clone(text),
            undecodable: None,
        }
    }
}

type PersistedEntries = FxHashMap<(String, Vec<u8>), Vec<u8>>;

/// In-memory [`PersistedReader`] substitute for testing persisted cache hits,
/// misses, and corruption guards without LMDB.
pub struct MemoryPersistedReader {
    entries: Mutex<PersistedEntries>,
    corrupt: AtomicBool,
}

impl MemoryPersistedReader {
    /// Creates an empty persisted reader.
    pub fn new() -> Self {
        Self {
            entries: Mutex::new(FxHashMap::default()),
            corrupt: AtomicBool::new(false),
        }
    }

    /// Stores raw bytes for `(table, key)`.
    pub fn insert(&self, table: impl Into<String>, key: Vec<u8>, value: Vec<u8>) {
        self.entries.lock().insert((table.into(), key), value);
    }

    /// Marks the reader as corrupt so callers observe [`PersistedReader::is_corrupt`].
    pub fn mark_corrupt(&self) {
        self.corrupt.store(true, Ordering::Release);
    }
}

impl Default for MemoryPersistedReader {
    fn default() -> Self {
        Self::new()
    }
}

impl PersistedReader for MemoryPersistedReader {
    fn read_bytes(&self, table: &str, key: &[u8], f: &mut dyn FnMut(&[u8]) -> bool) -> bool {
        if self.is_corrupt() {
            return false;
        }
        let guard = self.entries.lock();
        let Some(bytes) = guard.get(&(table.to_owned(), key.to_vec())) else {
            return false;
        };
        if !f(bytes) {
            self.mark_corrupt();
            return false;
        }
        true
    }

    fn identity(&self, path: &str, compilation: Option<&CompilationId>) -> [u8; 16] {
        let mut combined = path.to_owned();
        if let Some(comp) = compilation {
            combined.push(':');
            combined.push_str(&format!("{comp:?}"));
        }
        *ContentHash::of(&combined).as_bytes()
    }

    fn is_corrupt(&self) -> bool {
        self.corrupt.load(Ordering::Acquire)
    }
}

/// Deterministic [`ExtensionHost`] substitute that records invocations and
/// returns scripted [`PluginOutput`] values.
#[derive(Default)]
pub struct MockExtensionHost {
    extensions: Vec<ExtensionInfo>,
    outputs: Mutex<FxHashMap<(String, String), Result<PluginOutput, CallError>>>,
    calls: Mutex<Vec<(String, String)>>,
}

impl MockExtensionHost {
    /// Creates a mock host advertising `extensions`.
    pub fn new(extensions: Vec<ExtensionInfo>) -> Self {
        Self {
            extensions,
            outputs: Mutex::new(FxHashMap::default()),
            calls: Mutex::new(Vec::new()),
        }
    }

    /// Scripts the outcome returned when `id` evaluates `class_name`.
    pub fn script(
        &self,
        id: impl Into<String>,
        class_name: impl Into<String>,
        outcome: Result<PluginOutput, CallError>,
    ) {
        self.outputs
            .lock()
            .insert((id.into(), class_name.into()), outcome);
    }

    /// `(extension_id, class_name)` pairs passed to [`ExtensionHost::evaluate`].
    pub fn recorded_calls(&self) -> Vec<(String, String)> {
        self.calls.lock().clone()
    }
}

impl ExtensionHost for MockExtensionHost {
    fn extensions(&self) -> &[ExtensionInfo] {
        &self.extensions
    }

    fn evaluate(
        &self,
        id: &str,
        class: &ClassDecl,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<PluginOutput, CallError> {
        if cancelled() {
            return Err(CallError::Cancelled);
        }
        let key = (id.to_owned(), class.name.to_string());
        self.calls.lock().push(key.clone());
        self.outputs
            .lock()
            .get(&key)
            .cloned()
            .unwrap_or_else(|| Err(PluginFailure::NotLoaded(id.into()).into()))
    }
}

/// [`StampSource`] substitute simulating a platform or filesystem that supplies
/// no reliable [`vlie_core::FileStamp`], forcing content verification even
/// for settled files.
#[derive(Copy, Clone, Debug, Default)]
pub struct UnreliableStampSource;

impl StampSource for UnreliableStampSource {
    fn stamp(&self, meta: &std::fs::Metadata) -> Stamp {
        (meta.len(), meta.modified().ok(), None)
    }
}

/// Deterministic [`ProcessRunner`] substitute that records requests and returns
/// scripted responses without spawning child processes.
#[derive(Default)]
pub struct MockProcessRunner {
    responses: Mutex<FxHashMap<PathBuf, io::Result<ProcessOutput>>>,
    requests: Mutex<Vec<ProcessRequest>>,
}

impl MockProcessRunner {
    /// Creates an empty process runner.
    pub fn new() -> Self {
        Self::default()
    }

    /// Scripts `output` for invocations of `program`.
    pub fn script_ok(&self, program: impl Into<PathBuf>, output: ProcessOutput) {
        self.responses.lock().insert(program.into(), Ok(output));
    }

    /// Scripts an I/O error kind for invocations of `program`.
    pub fn script_err(&self, program: impl Into<PathBuf>, kind: io::ErrorKind, message: &str) {
        self.responses
            .lock()
            .insert(program.into(), Err(io::Error::new(kind, message)));
    }

    /// Returns all requests recorded so far in invocation order.
    pub fn recorded_requests(&self) -> Vec<ProcessRequest> {
        self.requests.lock().clone()
    }
}

impl ProcessRunner for MockProcessRunner {
    fn output(&self, request: &ProcessRequest) -> io::Result<ProcessOutput> {
        self.requests.lock().push(request.clone());
        let responses = self.responses.lock();
        match responses.get(&request.program) {
            Some(Ok(out)) => Ok(out.clone()),
            Some(Err(err)) => Err(io::Error::new(err.kind(), err.to_string())),
            None => Err(io::Error::new(
                io::ErrorKind::NotFound,
                format!(
                    "no mock response scripted for {}",
                    request.program.display()
                ),
            )),
        }
    }
}

/// Deterministic [`ReleaseTransport`] substitute returning scripted payloads.
#[derive(Default)]
pub struct MockReleaseTransport {
    payload: Mutex<Option<Vec<u8>>>,
    requests: Mutex<Vec<String>>,
}

impl MockReleaseTransport {
    /// Creates a transport returning `payload`.
    pub fn new(payload: Option<Vec<u8>>) -> Self {
        Self {
            payload: Mutex::new(payload),
            requests: Mutex::new(Vec::new()),
        }
    }

    /// Returns every requested URL in order.
    pub fn recorded_urls(&self) -> Vec<String> {
        self.requests.lock().clone()
    }
}

impl ReleaseTransport for MockReleaseTransport {
    fn get_bytes(&self, url: &str, max_bytes: u64) -> Option<Vec<u8>> {
        self.requests.lock().push(url.to_owned());
        let bytes = self.payload.lock().clone()?;
        (u64::try_from(bytes.len()).ok()? <= max_bytes).then_some(bytes)
    }
}

/// Controllable [`Clock`] substitute for deterministic time-based tests.
pub struct FakeClock {
    secs: AtomicU64,
}

impl FakeClock {
    /// Creates a clock starting at Unix timestamp `secs`.
    pub const fn new(secs: u64) -> Self {
        Self {
            secs: AtomicU64::new(secs),
        }
    }

    /// Advances the clock by `delta` seconds.
    pub fn advance(&self, delta: u64) {
        self.secs.fetch_add(delta, Ordering::AcqRel);
    }
}

impl Clock for FakeClock {
    fn now_unix_secs(&self) -> Option<u64> {
        Some(self.secs.load(Ordering::Acquire))
    }
}

/// In-memory [`PathProbe`] substitute for compiler option resolution tests.
#[derive(Default)]
pub struct MockPathProbe {
    existing: Mutex<FxHashSet<PathBuf>>,
    canonical: Mutex<FxHashMap<PathBuf, PathBuf>>,
}

impl MockPathProbe {
    /// Creates an empty path probe.
    pub fn new() -> Self {
        Self::default()
    }

    /// Marks `path` as existing.
    pub fn add_existing(&self, path: impl Into<PathBuf>) {
        self.existing.lock().insert(path.into());
    }

    /// Maps `link` to its canonical target `target`.
    pub fn add_canonical(&self, link: impl Into<PathBuf>, target: impl Into<PathBuf>) {
        let target = target.into();
        self.existing.lock().insert(target.clone());
        self.canonical.lock().insert(link.into(), target);
    }
}

impl PathProbe for MockPathProbe {
    fn exists(&self, path: &Path) -> bool {
        self.existing.lock().contains(path)
    }

    fn canonicalize(&self, path: &Path) -> io::Result<PathBuf> {
        if let Some(target) = self.canonical.lock().get(path) {
            return Ok(target.clone());
        }
        if self.existing.lock().contains(path) {
            return Ok(path.to_path_buf());
        }
        Err(io::Error::new(
            io::ErrorKind::NotFound,
            format!("missing mock path {}", path.display()),
        ))
    }
}

/// In-memory [`vlie_analysis::CostLedger`] substitute for deterministic
/// analysis scheduling tests without LMDB.
#[cfg(feature = "analysis")]
#[derive(Default)]
pub struct MemoryCostLedger {
    costs: Mutex<FxHashMap<[u8; 17], std::time::Duration>>,
}

#[cfg(feature = "analysis")]
impl MemoryCostLedger {
    /// Creates an empty in-memory cost ledger.
    pub fn new() -> Self {
        Self::default()
    }

    /// Returns the number of distinct recorded cost keys.
    pub fn len(&self) -> usize {
        self.costs.lock().len()
    }

    /// Returns `true` when no costs have been recorded.
    pub fn is_empty(&self) -> bool {
        self.costs.lock().is_empty()
    }
}

#[cfg(feature = "analysis")]
impl vlie_analysis::CostLedger for MemoryCostLedger {
    fn recall(&self, keys: &[vlie_analysis::CostKey]) -> Vec<Option<std::time::Duration>> {
        let guard = self.costs.lock();
        keys.iter()
            .map(|key| guard.get(&key.to_bytes()).copied())
            .collect()
    }

    fn record(&self, measured: &[(vlie_analysis::CostKey, std::time::Duration)]) {
        let mut guard = self.costs.lock();
        for &(key, duration) in measured {
            guard.insert(key.to_bytes(), duration);
        }
    }
}

/// In-memory [`vlie_ide_declaration_rendering::library::LibrarySourceReader`] substitute for
/// deterministic library-source tests without ZIP archives on disk.
#[cfg(feature = "ide")]
#[derive(Default)]
pub struct MemoryLibrarySourceReader {
    archives: Mutex<FxHashSet<PathBuf>>,
    entries: Mutex<FxHashMap<(PathBuf, String), String>>,
}

#[cfg(feature = "ide")]
impl MemoryLibrarySourceReader {
    /// Creates an empty in-memory library source reader.
    pub fn new() -> Self {
        Self::default()
    }

    /// Inserts an archive entry and marks `archive` as existing.
    pub fn insert_entry(
        &self,
        archive: impl Into<PathBuf>,
        entry_path: impl Into<String>,
        source: impl Into<String>,
    ) {
        let archive = archive.into();
        self.archives.lock().insert(archive.clone());
        self.entries
            .lock()
            .insert((archive, entry_path.into()), source.into());
    }
}

#[cfg(feature = "ide")]
struct MemorySourceArchive {
    entries: Vec<(String, String)>,
}

#[cfg(feature = "ide")]
impl vlie_ide_declaration_rendering::library::SourceArchive for MemorySourceArchive {
    fn len(&self) -> usize {
        self.entries.len()
    }

    fn index_for_name(&self, name: &str) -> Option<usize> {
        self.entries.iter().position(|(k, _)| k == name)
    }

    fn name_for_index(&self, index: usize) -> Option<String> {
        self.entries.get(index).map(|(k, _)| k.clone())
    }

    fn read_index(&mut self, index: usize) -> Option<String> {
        self.entries.get(index).map(|(_, v)| v.clone())
    }
}

#[cfg(feature = "ide")]
impl vlie_ide_declaration_rendering::library::LibrarySourceReader for MemoryLibrarySourceReader {
    fn open_archive(
        &self,
        archive: &Path,
    ) -> Option<Box<dyn vlie_ide_declaration_rendering::library::SourceArchive>> {
        if !self.archives.lock().contains(archive) {
            return None;
        }
        let mut entries: Vec<(String, String)> = self
            .entries
            .lock()
            .iter()
            .filter(|((arch, _), _)| arch == archive)
            .map(|((_, name), text)| (name.clone(), text.clone()))
            .collect();
        entries.sort_by(|a, b| a.0.cmp(&b.0));
        Some(Box::new(MemorySourceArchive { entries }))
    }

    fn archive_exists(&self, archive: &Path) -> bool {
        self.archives.lock().contains(archive)
    }
}

/// Scriptable [`vlie_mcp::EvalHost`] substitute for MCP session and tool
/// tests without running the Starlark evaluator or touching a workspace.
#[cfg(feature = "mcp")]
pub struct MockEvalHost {
    api_ref: String,
    scripts: Mutex<Vec<vlie_mcp::PackagedScript>>,
    outputs: Mutex<Vec<String>>,
    recorded_evals: Mutex<Vec<vlie_mcp::Code>>,
    outcome: Mutex<Result<vlie_mcp::EvalOutcome, vlie_mcp::EvalError>>,
}

#[cfg(feature = "mcp")]
impl MockEvalHost {
    /// Creates a mock host that returns `outcome` for every evaluation.
    pub fn new(
        api_ref: impl Into<String>,
        outcome: Result<vlie_mcp::EvalOutcome, vlie_mcp::EvalError>,
    ) -> Self {
        Self {
            api_ref: api_ref.into(),
            scripts: Mutex::new(Vec::new()),
            outputs: Mutex::new(Vec::new()),
            recorded_evals: Mutex::new(Vec::new()),
            outcome: Mutex::new(outcome),
        }
    }

    /// Registers a packaged script returned by [`vlie_mcp::EvalHost::scripts`].
    pub fn add_script(&self, script: vlie_mcp::PackagedScript) {
        self.scripts.lock().push(script);
    }

    /// Returns every script print output delivered through [`vlie_mcp::EvalHost::script_output`].
    pub fn recorded_outputs(&self) -> Vec<String> {
        self.outputs.lock().clone()
    }

    /// Returns every [`vlie_mcp::Code`] passed to [`vlie_mcp::EvalHost::eval`].
    pub fn recorded_evals(&self) -> Vec<vlie_mcp::Code> {
        self.recorded_evals.lock().clone()
    }
}

#[cfg(feature = "mcp")]
impl vlie_mcp::EvalHost for MockEvalHost {
    fn api_reference(&self) -> &str {
        &self.api_ref
    }

    fn scripts(&self, _root: &Path) -> Vec<vlie_mcp::PackagedScript> {
        self.scripts.lock().clone()
    }

    fn script_output(&self, text: &str) {
        self.outputs.lock().push(text.to_owned());
    }

    fn eval(
        &self,
        code: &vlie_mcp::Code,
        _options: &vlie_mcp::EvalOptions,
        context: &vlie_mcp::EvalContext<'_>,
    ) -> Result<vlie_mcp::EvalOutcome, vlie_mcp::EvalError> {
        if context.is_cancelled() {
            return Ok(vlie_mcp::EvalOutcome::error("cancelled"));
        }
        self.recorded_evals.lock().push(code.clone());
        self.outcome.lock().clone()
    }
}

#[cfg(feature = "xtask")]
pub mod xtask_files;

pub mod xtask_external;

#[cfg(feature = "xtask")]
pub mod xtask_github;

#[cfg(feature = "xtask")]
pub mod xtask_reports;

#[cfg(feature = "xtask")]
pub mod xtask_wait;

#[cfg(feature = "xtask")]
pub mod xtask_copy;

#[cfg(feature = "xtask")]
pub mod xtask_effects;

#[cfg(feature = "xtask")]
pub mod xtask_locks;
