// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Salsa tracked queries for bytecode stubs.
//!
//! Provides [`lookup_class_stub`], [`jar_class_index`], [`classpath_jar_indexes`]
//! and [`classpath_class_index`] queries, plus the [`StubDb`] trait for
//! ergonomic access.

use std::fs::File;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, LazyLock, OnceLock};

use rustc_hash::{FxHashMap, FxHashSet};
use smol_str::SmolStr;
use vlie_salsa::{ClasspathInput, Db, InternedPath, JarId};

use crate::automatic_module::JarModule;
use crate::class_references::ClassReferences;
use crate::class_stub::{ClassStub, UnreadableClass};
use crate::disk_cache::{self, default_cache_dir};
use crate::jar::{
    JarClassIndex, JarReadError, JarReader, KotlinFacades, MAX_ENTRY_BYTES, read_bounded,
};
use crate::library_callables::CallablesBuilder;
use crate::library_symbols::{LibrarySymbolIndex, library_class_name};
use crate::stub_memo::{Decoded, stub_memo};
use crate::symbol_cache::ArchiveValue;
use vlie_common::{
    ContentHash, FileStamp, SERVICE_DESCRIPTOR_PREFIX, archive_memo::ArchiveMemo,
    classpath_service_name,
};

/// Salsa tracked query that returns a `ClassStub` for a given class in a JAR or JDK source.
///
/// 1. Checks the disk cache (read-only, pure function of JAR contents).
/// 2. If miss: reads raw `.class` bytes from the JAR/JDK and parses via `cafebabe`.
/// 3. Keeps a named unreadable stub if present bytes fail to parse. Returns
///    `None` if the entry cannot be read or contains the wrong class.
///
/// A parsed stub goes to the cache writer, which commits it off the query's
/// thread, so the query reads the disk and never writes it (REQ-3114). An
/// LRU bounds the memos, because a long session reaches most of the JDK:
/// an evicted stub is read back from the disk cache (ADR-0862).
#[salsa::tracked(lru = 2048, returns(clone))]
pub fn lookup_class_stub<'db>(
    db: &'db dyn Db,
    jar: JarId<'db>,
    class_path: InternedPath<'db>,
) -> Option<Arc<ClassStub>> {
    let jar_path = jar.path(db);
    let jar_hash = jar.hash(db);
    let class_path_smol = class_path.path(db);
    let path_str = class_path_smol.as_str();

    // A `.kotlin_builtins`-declared class has no `.class` to parse; its stub was
    // built when the archive was indexed. Recover the FQN from the sentinel path
    // and serve the parsed stub (kind, modality, supertypes) from the index.
    if let Some(fqn) = path_str.strip_prefix(crate::jar::BUILTINS_SENTINEL_PREFIX) {
        return jar_class_index(db, jar)
            .builtin_stub(fqn)
            .cloned()
            .map(Arc::new);
    }

    // Salsa memoizes this query per database, so within one analysis the stub is
    // parsed at most once. Across databases (e.g. one per gold fixture), a
    // bounded sharded process-global memo serves hot JDK/stdlib stubs without
    // hitting LMDB or archive decoding on every database, while its
    // hard cap keeps process memory bounded over large workspaces (ADR-0874).
    load_class_stub_cached(jar_path.as_str(), jar_hash, path_str)
}

/// Size this crate's memo capacities for `budget`.
pub fn set_memo_capacity(db: &mut dyn Db, budget: vlie_common::MemoBudget) {
    // A stub is small and read across every file, so each worker keeps a
    // wide neighborhood of them.
    if let Some(cap) = budget.capacity(2048, 64) {
        lookup_class_stub::set_lru_capacity(db, cap);
    }
}

/// Load a `ClassStub` from the in-memory memo or shared disk cache, else read
/// and parse the archive and queue the result for the cache writer, so it
/// persists across processes.
pub(crate) fn load_class_stub_cached(
    jar_path: &str,
    jar_hash: [u8; 16],
    path_str: &str,
) -> Option<Arc<ClassStub>> {
    load_class_stub_through(
        &mut ClassReader::new(Path::new(jar_path), jar_hash),
        jar_hash,
        path_str,
        Decoding::Lookup,
    )
    .ok()
    .flatten()
}

/// Why a class is decoded, which decides whether its stub is stored.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Decoding {
    /// Something asked for this class, and the next process is likely to.
    Lookup,
    /// A symbol index build reads each class source can name and stores what
    /// it makes of them. Storing each stub too would write tens of megabytes
    /// for a JDK, almost none of which is read again.
    WholeArchive,
}

/// [`load_class_stub_cached`] reading through `reader`, which a caller that
/// loads many classes of one archive opens once. `Ok(None)` is a class that
/// contains a different class; `Err` is a class that could not be read,
/// which a caller that stores what it builds from stubs must not take for
/// an empty class.
fn load_class_stub_through(
    reader: &mut ClassReader<'_>,
    jar_hash: [u8; 16],
    path_str: &str,
    decoding: Decoding,
) -> Result<Option<Arc<ClassStub>>, ReadError> {
    // An unreadable archive at scan time has no content identity. It can
    // become readable later, but no other archive can reuse that result.
    if jar_hash == [0; 16] {
        return crate::timing::measure_decode(|| read_stub(reader, path_str));
    }
    let ready = |decoded: &Decoded| decoded.stored || decoding == Decoding::WholeArchive;
    if let Some(decoded) = stub_memo().get(jar_hash, path_str).filter(ready) {
        return Ok(Some(decoded.stub));
    }
    let flight = stub_memo().flight(jar_hash, path_str);
    let _decoding = flight.lock();
    let publisher = (decoding == Decoding::Lookup)
        .then(|| disk_cache::begin_library_publisher(&shared_cache_dir()))
        .flatten();
    // Another database may have filled the memo while this caller waited.
    let loaded = match stub_memo().get(jar_hash, path_str) {
        Some(decoded) if ready(&decoded) => return Ok(Some(decoded.stub)),
        Some(decoded) => Some(decoded),
        None => crate::timing::measure_decode(|| decode_class_stub(reader, jar_hash, path_str))?,
    };
    let Some(mut decoded) = loaded else {
        return Ok(None);
    };
    if !reader.current {
        return Ok(Some(decoded.stub));
    }
    if !decoded.stored
        && let Some(publisher) = publisher
    {
        decoded.stored = crate::cache_writer::queue(
            Some(disk_cache::archive_location(reader.path)),
            jar_hash,
            path_str,
            decoded.stub.clone(),
            publisher,
        );
    }
    stub_memo().insert(jar_hash, path_str, decoded.clone());
    Ok(Some(decoded.stub))
}

/// The shared cache's directory, resolved from the environment once per
/// process, and shared with every stub queued for the writer.
fn shared_cache_dir() -> Arc<Path> {
    static CACHE_DIR: OnceLock<Arc<Path>> = OnceLock::new();
    CACHE_DIR
        .get_or_init(|| Arc::from(default_cache_dir(None)))
        .clone()
}

/// The stub the shared disk cache holds, or else the one the class file
/// parses to, which is not stored yet.
fn decode_class_stub(
    reader: &mut ClassReader<'_>,
    jar_hash: [u8; 16],
    path_str: &str,
) -> Result<Option<Decoded>, ReadError> {
    match disk_cache::read_class_stub_from_cache(jar_hash, path_str, &shared_cache_dir()) {
        Ok(Some(stub)) => {
            return Ok(Some(Decoded {
                stub: Arc::new(stub),
                stored: true,
            }));
        }
        Ok(None) => {}
        Err(e) => tracing::debug!("stub cache read error: {}", e),
    }
    Ok(read_stub(reader, path_str)?.map(|stub| Decoded {
        stub,
        stored: false,
    }))
}

/// Whether the entry `entry` of the archive at `archive` is where the class
/// `fqn` belongs: its path, after the directories that kind of archive puts
/// before a package, is `fqn` exactly, as javac's `ClassReader` requires.
fn path_names_class(archive: &Path, entry: &str, fqn: &str) -> bool {
    let stem = entry.rsplit_once('.').map_or(entry, |(stem, _)| stem);
    let after_first = |path| str::split_once(path, '/').map_or(path, |(_, rest)| rest);
    let name = if is_jimage_path(archive) && entry.starts_with('/') {
        // `/<module>/`
        after_first(stem.strip_prefix('/').unwrap_or(stem))
    } else if crate::jar::is_ct_sym_path(archive) && entry.ends_with(".sig") {
        // `<releases>/`, then `<module>/` from release 9 on. Every JDK
        // module's name is dotted, which no package directory is.
        let rest = after_first(stem);
        match rest.split_once('/') {
            Some((module, class)) if module.contains('.') => class,
            _ => rest,
        }
    } else {
        // A multi-release JAR's `META-INF/versions/<N>/`
        stem.strip_prefix("META-INF/versions/")
            .map_or(stem, after_first)
    };
    name.split('/').eq(fqn.split('.'))
}

/// The binary name an entry path gives a class whose bytes cannot be decoded.
fn archive_entry_binary_name(archive: &Path, path_str: &str) -> SmolStr {
    let class_path = path_str
        .strip_prefix("META-INF/versions/")
        .and_then(|path| path.split_once('/').map(|(_, class)| class))
        .unwrap_or(path_str);
    let class_path = if is_jimage_path(archive) && class_path.starts_with('/') {
        class_path
            .trim_start_matches('/')
            .split_once('/')
            .map_or(class_path, |(_, class)| class)
    } else if crate::jar::is_ct_sym_path(archive) && class_path.ends_with(".sig") {
        let class = class_path
            .split_once('/')
            .map_or(class_path, |(_, class)| class);
        match class.split_once('/') {
            Some((module, tail)) if module.contains('.') => tail,
            _ => class,
        }
    } else {
        class_path
    };
    let stem = class_path
        .rsplit_once('.')
        .map_or(class_path, |(stem, _)| stem);
    SmolStr::from(stem.replace('/', "."))
}

fn read_stub(
    reader: &mut ClassReader<'_>,
    path_str: &str,
) -> Result<Option<Arc<ClassStub>>, ReadError> {
    let bytes = reader.read(path_str).inspect_err(|e| {
        tracing::debug!("failed to read class bytes: {}", e);
    })?;

    // 3. Parse, then write back to the disk cache (best-effort).
    match crate::class_parser::parse_class_from_bytes(&bytes) {
        // javac rejects a class file holding another class than its path
        // names (`class.file.wrong.class`), so it supplies neither.
        Ok(stub) if !path_names_class(reader.path, path_str, &stub.fqn) => {
            tracing::debug!("{path_str} holds the class {}", stub.fqn);
            Ok(None)
        }
        Ok(mut stub) => {
            // `ct.sym` holds synthetic `.sig` files stamped with the host
            // JDK's own class-file version (e.g. 69.0 in JDK 25) for every
            // historical `--release`, even when a compilation runs an older
            // toolchain JDK. Their header version is an artifact of the host
            // `ct.sym`, not a bytecode version javac rejects or warns on
            // (BUG-1011, REQ-9472).
            if crate::jar::is_ct_sym_path(reader.path) && path_str.ends_with(".sig") {
                stub.read_notes.major = 0;
                stub.read_notes.minor = 0;
            }
            Ok(Some(Arc::new(stub)))
        }
        Err(e) => {
            tracing::debug!("failed to parse class: {}", e);
            let mut stub = ClassStub::new(archive_entry_binary_name(reader.path, path_str));
            stub.unreadable = Some(UnreadableClass::ParseFailed(smol_str::format_smolstr!(
                "{e}"
            )));
            Ok(Some(Arc::new(stub)))
        }
    }
}

/// Salsa tracked query that returns the class index for a JAR or JDK source.
///
/// Builds a [`JarClassIndex`] containing all class FQNs in the archive.
/// For JDK jimage, paths include the module prefix (e.g. `/java.base/java/lang/Object.class`).
///
/// An entry naming a source set of a Kotlin Multiplatform composite
/// metadata archive serves that source set's klib alone; the archive itself
/// is indexed once, whichever source sets the classpath reads.
#[salsa::tracked(returns(clone))]
pub fn jar_class_index<'db>(db: &'db dyn Db, jar: JarId<'db>) -> Arc<JarClassIndex> {
    jar_class_index_view(db, jar).0
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum IndexState {
    Current,
    Unhashed,
    Unreadable,
    Replaced,
}

/// The index and whether it is known to belong to the requested content.
/// Derived persistent answers must also honor the index's provenance.
#[salsa::tracked(returns(clone))]
fn jar_class_index_view<'db>(db: &'db dyn Db, jar: JarId<'db>) -> (Arc<JarClassIndex>, IndexState) {
    let jar_path = jar.path(db);
    let built =
        cached_jar_class_index_state(Path::new(jar_path.as_str()), jar.hash(db), jar.release(db));
    let index = built.index;
    let state = if built.failure.is_some() {
        IndexState::Unreadable
    } else if built.current {
        IndexState::Current
    } else if jar.hash(db) == [0; 16] {
        IndexState::Unhashed
    } else {
        IndexState::Replaced
    };
    let index = match jar.source_set(db) {
        Some(source_set) => {
            static VIEWS: LazyLock<ArchiveMemo<(IndexIdentity, SmolStr), Arc<JarClassIndex>>> =
                LazyLock::new(|| ArchiveMemo::new(256));
            VIEWS.get_or_init((IndexIdentity(index.clone()), source_set.clone()), || {
                Arc::new(index.source_set(source_set))
            })
        }
        None => index,
    };
    (index, state)
}

/// Salsa tracked query that returns the module a classpath JAR is: an
/// explicit module with its own descriptor if genuinely modular, an automatic
/// module otherwise. See [`crate::automatic_module_name`].
#[salsa::tracked(returns(clone))]
pub fn jar_module<'db>(db: &'db dyn Db, jar: JarId<'db>) -> Option<Arc<JarModule>> {
    let jar_path = jar.path(db);
    // Opens the archive and reads its manifest, so it belongs to the decode
    // budget rather than to file analysis. Missing this attributed a
    // classpath scan to whichever source file triggered it — `module-info.java`
    // read as the most expensive file in a project while containing no code.
    crate::timing::measure_decode(|| {
        jar_module_once(Path::new(jar_path.as_str()), jar.hash(db), jar.release(db))
    })
}

/// The module the archive at `path` is, read once per process for each
/// version of the archive.
///
/// Reading it opens the archive and walks its central directory, and
/// [`jar_module`] runs once per database, so a process such as the gold
/// suite, which opens thousands of databases over the same archives, read
/// each one thousands of times. The key is the archive's fingerprint, which
/// changes with its path, size or modification time.
fn jar_module_once(path: &Path, hash: [u8; 16], release: Option<u16>) -> Option<Arc<JarModule>> {
    type Key = (u64, [u8; 16]);
    type Value = (Option<Arc<JarModule>>, bool);
    static MEMO: LazyLock<ArchiveMemo<Key, Value>> = LazyLock::new(|| ArchiveMemo::new(1024));
    let (fingerprint, is_dir) = entry_fingerprint(path, release);
    if is_dir {
        return crate::automatic_module::exploded_module(path).map(Arc::new);
    }
    if is_jimage_path(path) {
        return None;
    }
    MEMO.get_or_init_if(
        (fingerprint, hash),
        || {
            let (module, identity) = crate::automatic_module::identified_jar_module(path, release);
            (module.map(Arc::new), matches_identity(hash, identity))
        },
        |(_, current)| *current,
    )
    .0
}

/// Salsa tracked query that returns the service providers an archive or a
/// class directory declares: each `META-INF/services/<service>` file, by
/// service, with the binary names it lists, as `java.util.ServiceLoader`
/// reads one — a `#` starts a comment, and blank lines and repeats are
/// dropped. A JDK image declares none here.
#[salsa::tracked(returns(clone))]
pub fn jar_services<'db>(
    db: &'db dyn Db,
    jar: JarId<'db>,
) -> Arc<FxHashMap<SmolStr, Vec<SmolStr>>> {
    let jar_path = jar.path(db);
    crate::timing::measure_decode(|| services_once(Path::new(jar_path.as_str()), jar.hash(db)))
}

/// Each service an archive declares, with the binary names of its providers.
type Services = FxHashMap<SmolStr, Vec<SmolStr>>;

/// The service providers the archive or class directory at `path` declares,
/// with an archive's read once per process for each version of it.
///
/// Reading an archive's services opens it and walks its central directory,
/// and [`jar_services`] runs once per database, so the gold suite, which
/// opens thousands of databases over the same archives, read the JDK's and
/// every fixture jar's directory thousands of times: most of a theme's run.
/// A class directory's files change in place, so it is read every time.
fn services_once(path: &Path, hash: [u8; 16]) -> Arc<Services> {
    type Key = (u64, [u8; 16]);
    static MEMO: LazyLock<ArchiveMemo<Key, (Arc<Services>, bool)>> =
        LazyLock::new(|| ArchiveMemo::new(1024));
    // The kind comes from the metadata the fingerprint reads anyway, and a
    // directory is read without digesting its tree.
    let (fingerprint, is_dir) = entry_fingerprint(path, None);
    if is_dir {
        return Arc::new(read_directory_services(path));
    }
    if is_jimage_path(path) {
        return Arc::default();
    }
    MEMO.get_or_init_if(
        (fingerprint, hash),
        || {
            let Ok((archive, identity)) = crate::jar::open_archive_identified(path) else {
                return (Arc::default(), false);
            };
            (
                Arc::new(read_archive_services_from(archive)),
                matches_identity(hash, identity),
            )
        },
        |(_, current)| *current,
    )
    .0
}

/// Whether a proven archive identity matches the scanned digest.
pub(crate) fn matches_identity(hash: [u8; 16], actual: Option<ContentHash>) -> bool {
    hash != [0; 16] && actual.is_some_and(|identity| identity.as_bytes() == &hash)
}

/// The providers of `service` that the archive or directory `jar` declares.
pub fn service_providers<'db>(db: &'db dyn Db, jar: JarId<'db>, service: &str) -> Vec<SmolStr> {
    jar_services(db, jar)
        .get(service)
        .cloned()
        .unwrap_or_default()
}

/// The providers of `service` that the archive or class directory at `path`
/// declares, read from disk with no database, for a tool that reads a path
/// no workspace holds, such as a build's processor path.
pub fn archive_service_providers(path: &Path, service: &str) -> Vec<SmolStr> {
    if is_jimage_path(path) && !path.is_dir() {
        return Vec::new();
    }
    // Opened as an archive first, which costs no `stat`; a path that is no
    // archive is read as a class directory.
    let mut services = match crate::jar::open_archive(path) {
        Ok(archive) => read_archive_services_from(archive),
        Err(_) => read_directory_services(path),
    };
    services.remove(service).unwrap_or_default()
}

/// Accumulates the providers each `META-INF/services` file lists.
fn add_providers(services: &mut Services, service: &str, text: &str) {
    let providers = services.entry(SmolStr::new(service)).or_default();
    let mut seen: FxHashSet<_> = providers.iter().cloned().collect();
    for line in text.lines() {
        let name = line.split('#').next().unwrap_or("").trim();
        if !name.is_empty() && !seen.contains(name) {
            let name = SmolStr::new(name);
            seen.insert(name.clone());
            providers.push(name);
        }
    }
}

fn read_directory_services(path: &Path) -> Services {
    let mut services = Services::default();
    let directory = path.join(SERVICE_DESCRIPTOR_PREFIX.trim_end_matches('/'));
    // The fingerprint walks ordinary directories without following links.
    // Use the same entry scope when reading a directory's service files.
    if ![path.join("META-INF"), directory.clone()]
        .iter()
        .all(|dir| std::fs::symlink_metadata(dir).is_ok_and(|metadata| metadata.is_dir()))
    {
        return services;
    }
    let Ok(entries) = std::fs::read_dir(directory) else {
        return services;
    };
    for entry in entries.filter_map(Result::ok) {
        if !entry.file_type().is_ok_and(|kind| kind.is_file()) {
            continue;
        }
        let name = entry.file_name().to_string_lossy().into_owned();
        if let Ok(file) = File::open(entry.path())
            && let Ok(bytes) = read_bounded(file, 4 << 20, "service provider file")
            && let Ok(text) = std::str::from_utf8(&bytes)
        {
            add_providers(&mut services, &name, text);
        }
    }
    services
}

fn read_archive_services_from<R: std::io::Read + std::io::Seek>(
    mut archive: zip::ZipArchive<R>,
) -> Services {
    let mut services = Services::default();
    let names: Vec<String> = archive
        .file_names()
        .filter_map(Result::ok)
        .filter(|name| classpath_service_name(name).is_some())
        .map(std::borrow::Cow::into_owned)
        .collect();
    for name in names {
        let Ok(entry) = archive.by_name(&name) else {
            continue;
        };
        if let Some(service) = classpath_service_name(&name)
            && let Ok(bytes) = read_bounded(entry, 4 << 20, "service provider file")
            && let Ok(text) = std::str::from_utf8(&bytes)
        {
            add_providers(&mut services, service, text);
        }
    }
    services
}

/// The module name a classpath JAR is known under — its own declared name if
/// genuinely modular, its automatic-module name otherwise.
pub fn jar_module_name<'db>(db: &'db dyn Db, jar: JarId<'db>) -> Option<SmolStr> {
    jar_module(db, jar).map(|module| module.name.clone())
}

/// Build (or load) the FQN index for one archive, memoizing across databases.
///
/// The memory and disk caches share a content and release key.
/// The memo is **single-flight**: concurrent misses for one archive produce
/// exactly one build, and the rest wait for it. The map's lock is taken only to
/// hand out the per-archive slot, never held across the build — so an archive
/// being indexed blocks only the threads that want that same archive, and a
/// thread wanting a different one is never delayed behind it.
fn cached_jar_class_index(
    archive: &Path,
    hash: [u8; 16],
    release: Option<u16>,
) -> Arc<JarClassIndex> {
    cached_jar_class_index_state(archive, hash, release).index
}

fn cached_jar_class_index_state(
    archive: &Path,
    hash: [u8; 16],
    release: Option<u16>,
) -> BuiltIndex {
    crate::timing::measure_decode(|| cached_jar_class_index_inner(archive, hash, release))
}

/// Standalone release views lack a classpath hash. Use the same open-file
/// identity cache as classpath scans and binary readers.
fn fallback_hash(path: &Path) -> Option<[u8; 16]> {
    #[cfg(test)]
    tests::FALLBACK_HASH_LOOKUPS.set(tests::FALLBACK_HASH_LOOKUPS.get() + 1);
    let mut file = File::open(path).ok()?;
    if !file.metadata().ok()?.is_file() {
        return None;
    }
    Some(
        *ContentHash::of_open_archive_cached(&mut file)
            .ok()?
            .as_bytes(),
    )
}

fn index_from_path(path: &Path, release: Option<u16>) -> Arc<JarClassIndex> {
    let Some(hash) = fallback_hash(path) else {
        return Arc::default();
    };
    cached_jar_class_index(path, hash, release)
}

/// An archive index and whether the bytes it was built from still carry the
/// content hash it was asked for.
#[derive(Clone)]
struct BuiltIndex {
    index: Arc<JarClassIndex>,
    current: bool,
    /// Why the archive couldn't be read, when the index is empty for that.
    failure: Option<Arc<IndexFailure>>,
}

/// An archive that couldn't be read. Everyone whose classpath names it is to
/// hear of it, not only whoever read it first for all of them.
struct IndexFailure {
    reason: Arc<str>,
    told: vlie_common::context::OncePerContext,
}

/// Share warning state independently of the transient failed index.
/// A path error must not occupy the content-keyed class index slot.
fn index_failure(path: &Path, error: &ReadError) -> Arc<IndexFailure> {
    type Key = (PathBuf, Arc<str>);
    static WARNINGS: LazyLock<ArchiveMemo<Key, Arc<IndexFailure>>> =
        LazyLock::new(|| ArchiveMemo::new(1024));
    let reason: Arc<str> = Arc::from(error.to_string());
    WARNINGS.get_or_init((path.to_owned(), reason.clone()), || {
        Arc::new(IndexFailure {
            reason,
            told: vlie_common::context::OncePerContext::default(),
        })
    })
}

fn cached_jar_class_index_inner(
    archive: &Path,
    hash: [u8; 16],
    release: Option<u16>,
) -> BuiltIndex {
    type Key = ([u8; 16], Option<u16>);
    static MEMO: LazyLock<ArchiveMemo<Key, BuiltIndex>> = LazyLock::new(|| ArchiveMemo::new(1024));
    let build = || build_archive_index(archive, hash, release);
    // Without an identity the result can never be admitted. In particular
    // there is no need to walk a directory just to compute a temporary key.
    let built = if hash == [0; 16] {
        build()
    } else {
        MEMO.get_or_init_if((hash, release), build, |built| built.current)
    };
    if let Some(failure) = &built.failure
        && failure.told.is_first()
    {
        tracing::warn!("failed to index {}: {}", archive.display(), failure.reason);
    }
    built
}

/// Read one archive's index from the shared cache, or build it from the
/// archive and queue it for the cache.
fn build_archive_index(archive: &Path, hash: [u8; 16], release: Option<u16>) -> BuiltIndex {
    // Layer 2: shared on-disk index.
    if hash != [0; 16]
        && let Some(idx) = disk_cache::read_archive_index(&hash, release)
    {
        return BuiltIndex {
            index: Arc::new(idx),
            current: true,
            failure: None,
        };
    }

    // Miss: build from the archive, then persist for other processes. The
    // entry is opened first, which costs no `stat`; only a path that fails
    // to open is asked whether it is a class directory, whatever its name.
    let publisher = (hash != [0; 16])
        .then(|| disk_cache::begin_library_publisher(&default_cache_dir(None)))
        .flatten();
    CLASS_INDEX_BUILDS.fetch_add(1, Ordering::Relaxed);
    let result = build_file_index(archive, hash, release).or_else(|error| {
        if archive.is_dir() {
            build_directory_index(archive, hash).map_err(ReadError::Io)
        } else {
            Err(error)
        }
    });
    let (index, identity, failure) = match result {
        Ok((index, identity)) => (index, identity, None),
        Err(error) => (
            JarClassIndex::default(),
            None,
            Some(index_failure(archive, &error)),
        ),
    };
    let index = Arc::new(index);
    // The identity belongs to the archive that supplied the names and
    // metadata, or to the same directory snapshot that supplied the names.
    let current = matches_identity(hash, identity);
    if current
        && failure.is_none()
        && let Some(publisher) = publisher
    {
        crate::cache_writer::queue_index(
            Some(disk_cache::archive_location(archive)),
            hash,
            release,
            index.clone(),
            publisher,
        );
    }
    BuiltIndex {
        index,
        current,
        failure,
    }
}

/// Read the index and its provenance from the same opened archive.
fn build_file_index(
    archive: &Path,
    hash: [u8; 16],
    release: Option<u16>,
) -> Result<(JarClassIndex, Option<ContentHash>), ReadError> {
    if is_jimage_path(archive) {
        let image = crate::jimage::JImage::open_for_hash(archive, hash)
            .map_err(|error| ReadError::Jdk(error.into()))?;
        let mut index = JarClassIndex::default();
        for (fqn, path) in crate::jdk::jimage_entries(&image) {
            index.insert(fqn, path);
        }
        return Ok((index, Some(image.identity())));
    }
    let (opened, identity) =
        crate::jar::open_archive_identified(archive).map_err(ReadError::Jar)?;
    let index = match release {
        Some(release) if crate::jar::is_ct_sym_path(archive) => {
            JarClassIndex::build_from_ct_sym_archive(&opened, release)
        }
        _ => JarClassIndex::build_from_open_archive(archive, opened, release),
    }
    .map_err(ReadError::Jar)?;
    Ok((index, identity))
}

/// Build (or load) one archive's index without a database, for the prefetch.
///
/// Prefetch workers use the archive digest and release without borrowing
/// a database or holding a Salsa revision.
pub(crate) fn warm_archive_index(
    archive: &Path,
    hash: [u8; 16],
    release: Option<u16>,
) -> Arc<JarClassIndex> {
    crate::timing::in_background(|| cached_jar_class_index(archive, hash, release))
}

/// The archive indexes this process built from archives, which one read from
/// the shared library cache does not count.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct IndexBuilds {
    /// Archive class indexes.
    pub class_indexes: usize,
    /// Archive symbol indexes.
    pub symbol_indexes: usize,
    /// Searches of an archive's class files for Kotlin metadata.
    pub kotlin_searches: usize,
}

static CLASS_INDEX_BUILDS: AtomicUsize = AtomicUsize::new(0);
static SYMBOL_INDEX_BUILDS: AtomicUsize = AtomicUsize::new(0);
static KOTLIN_SEARCHES: AtomicUsize = AtomicUsize::new(0);

/// How many archive indexes this process has built so far, so a restart over
/// an unchanged classpath is seen to build none (REQ-7432).
pub fn index_builds() -> IndexBuilds {
    IndexBuilds {
        class_indexes: CLASS_INDEX_BUILDS.load(Ordering::Relaxed),
        symbol_indexes: SYMBOL_INDEX_BUILDS.load(Ordering::Relaxed),
        kotlin_searches: KOTLIN_SEARCHES.load(Ordering::Relaxed),
    }
}

/// Salsa tracked query that returns the declarations an archive offers
/// `workspace/symbol`: its types and their members, as a persisted FST
/// (SPC-0270).
///
/// It reads the archive's class index, so a changed archive builds a new
/// one, and the shared library cache serves the rest: a process that
/// indexed the same content before leaves its index there.
#[salsa::tracked(returns(clone))]
pub fn jar_symbol_index<'db>(db: &'db dyn Db, jar: JarId<'db>) -> Arc<LibrarySymbolIndex> {
    let (classes, state) = jar_class_index_view(db, jar);
    let path = Path::new(jar.path(db).as_str());
    let cancelled = || db.unwind_if_revision_cancelled();
    if state != IndexState::Current {
        // A transient class index describes the archive that was read. Do
        // not mix its classes with stubs or symbol indexes of the old key.
        return build_archive_symbols(
            path,
            [0; 16],
            jar.release(db),
            jar.source_set(db).as_ref(),
            &classes,
            &cancelled,
        )
        .index;
    }
    cached_jar_symbol_index(
        path,
        jar.hash(db),
        jar.release(db),
        jar.source_set(db).as_ref(),
        &classes,
        // A cold build reads every class of the archive, so it gives way to
        // a newer revision between classes.
        &cancelled,
    )
}

/// The symbol index of an archive that can declare top-level Kotlin
/// functions, properties or typealiases, whose
/// [`callables`](LibrarySymbolIndex::callables) hold them, and `None` for
/// any other archive.
///
/// Building a symbol index parses every class of its archive, so none is
/// built for an archive without a file facade. A JDK holds none, and most
/// Kotlin archives list theirs in a module file. Any other archive is
/// searched once for a class with Kotlin metadata, and the shared library
/// cache keeps the answer.
pub fn jar_callable_index<'db>(
    db: &'db dyn Db,
    jar: JarId<'db>,
) -> Option<Arc<LibrarySymbolIndex>> {
    jar_may_hold_callables(db, jar).then(|| jar_symbol_index(db, jar))
}

/// Whether an archive can hold a Kotlin file facade.
#[salsa::tracked(returns(copy))]
fn jar_may_hold_callables<'db>(db: &'db dyn Db, jar: JarId<'db>) -> bool {
    let path = jar.path(db);
    let archive = Path::new(path.as_str());
    if (is_jimage_path(archive) || crate::jar::is_ct_sym_path(archive)) && !archive.is_dir() {
        return false;
    }
    let (classes, state) = jar_class_index_view(db, jar);
    if state != IndexState::Current {
        return true;
    }
    match classes.kotlin_facades() {
        KotlinFacades::Present => true,
        KotlinFacades::Absent => false,
        KotlinFacades::Unknown => has_kotlin_classes(
            archive,
            jar.hash(db),
            jar.release(db),
            jar.source_set(db).as_ref(),
            &classes,
            &|| db.unwind_if_revision_cancelled(),
        ),
    }
}

/// Whether the archive has a class file with Kotlin metadata, from the
/// shared library cache or else the class files, which are searched and not
/// parsed.
fn has_kotlin_classes(
    archive: &Path,
    hash: [u8; 16],
    release: Option<u16>,
    source_set: Option<&SmolStr>,
    classes: &JarClassIndex,
    cancelled: &dyn Fn(),
) -> bool {
    if hash != [0; 16]
        && let Some(known) = crate::symbol_cache::read_kotlin_classes(
            &hash,
            release,
            source_set.map(SmolStr::as_str),
        )
    {
        return known;
    }
    let publisher = (hash != [0; 16])
        .then(|| disk_cache::begin_library_publisher(&default_cache_dir(None)))
        .flatten();
    KOTLIN_SEARCHES.fetch_add(1, Ordering::Relaxed);
    let mut reader = ClassReader::new(archive, hash);
    let mut found = false;
    let mut complete = true;
    for (binary, entry) in classes.iter() {
        cancelled();
        if library_class_name(binary).is_none() {
            continue;
        }
        match reader.read(entry.path()) {
            Ok(bytes) if has_kotlin_metadata(&bytes) => {
                found = true;
                break;
            }
            Ok(_) => {}
            // Whether an unreadable class is a facade is unknown, so the
            // symbol index decides, and the answer isn't stored.
            Err(_) => complete = false,
        }
    }
    // As for the indexes, bytes replaced after the scan hashed them must not
    // be filed under the earlier digest (REQ-3108).
    if complete
        && reader.current
        && let Some(publisher) = publisher
    {
        crate::cache_writer::queue_archive_value(
            Some(disk_cache::archive_location(archive)),
            hash,
            release,
            source_set.cloned(),
            ArchiveValue::KotlinClasses(found),
            publisher,
        );
    }
    found || !complete || !reader.current
}

/// Whether the class file `bytes` can carry a `kotlin.Metadata` annotation,
/// whose descriptor its constant pool then spells.
pub fn has_kotlin_metadata(bytes: &[u8]) -> bool {
    const DESCRIPTOR: &[u8] = b"Lkotlin/Metadata;";
    bytes
        .windows(DESCRIPTOR.len())
        .any(|window| window == DESCRIPTOR)
}

/// An archive's symbol index and whether the bytes it was built from still
/// carry the content hash it was asked for.
#[derive(Clone)]
struct BuiltSymbols {
    index: Arc<LibrarySymbolIndex>,
    current: bool,
}

/// Build (or load) one archive's symbol index, memoizing across databases
/// with the single-flight memo the class index uses.
fn cached_jar_symbol_index(
    archive: &Path,
    hash: [u8; 16],
    release: Option<u16>,
    source_set: Option<&SmolStr>,
    classes: &JarClassIndex,
    cancelled: &dyn Fn(),
) -> Arc<LibrarySymbolIndex> {
    let fingerprint = (hash, release, source_set.cloned());
    type Key = ([u8; 16], Option<u16>, Option<SmolStr>);
    static MEMO: LazyLock<ArchiveMemo<Key, BuiltSymbols>> = LazyLock::new(|| ArchiveMemo::new(256));
    let built = MEMO.get_or_init_if(
        fingerprint,
        || build_archive_symbols(archive, hash, release, source_set, classes, cancelled),
        |built| built.current,
    );
    built.index
}

/// Read one archive's symbol index from the shared cache, or build it from
/// the archive's classes and queue it for the cache.
fn build_archive_symbols(
    archive: &Path,
    hash: [u8; 16],
    release: Option<u16>,
    source_set: Option<&SmolStr>,
    classes: &JarClassIndex,
    cancelled: &dyn Fn(),
) -> BuiltSymbols {
    if hash != [0; 16]
        && let Some(index) = crate::symbol_cache::read_archive_symbols(
            &hash,
            release,
            source_set.map(SmolStr::as_str),
        )
    {
        return BuiltSymbols {
            index: Arc::new(index),
            current: true,
        };
    }
    let publisher = (hash != [0; 16])
        .then(|| disk_cache::begin_library_publisher(&default_cache_dir(None)))
        .flatten();
    SYMBOL_INDEX_BUILDS.fetch_add(1, Ordering::Relaxed);
    // The archive opens once for every class its stub cache misses.
    let mut reader = ClassReader::new(archive, hash);
    let mut entries = Vec::new();
    let mut callables = CallablesBuilder::default();
    let facades = classes.module_facades();
    let mut complete = true;
    for (binary, entry) in classes.iter() {
        cancelled();
        let Some(name) = library_class_name(binary) else {
            continue;
        };
        let builtin = entry
            .path()
            .strip_prefix(crate::jar::BUILTINS_SENTINEL_PREFIX);
        let decoded;
        let stub = match builtin {
            Some(fqn) => classes.builtin_stub(fqn),
            None => {
                decoded = match load_class_stub_through(
                    &mut reader,
                    hash,
                    entry.path(),
                    Decoding::WholeArchive,
                ) {
                    Ok(stub) => stub,
                    Err(_) => {
                        // An unreadable class may still have members.
                        complete = false;
                        None
                    }
                };
                decoded.as_deref()
            }
        };
        let stub = stub.filter(|stub| !stub.parse_failed());
        crate::library_symbols::class_entries(&name, stub, &mut entries);
        // Name resolution finds a facade through its archive's module file
        // when there is one, so the table lists no facade the file lacks. A
        // module file never names a metadata-only package.
        if let Some(stub) = stub
            && (builtin.is_some()
                || facades
                    .as_ref()
                    .is_none_or(|named| named.contains(binary.as_str())))
        {
            callables.add(binary, stub);
        }
    }
    let index = Arc::new(LibrarySymbolIndex::from_parts(entries, callables.finish()));
    // As for the class index, bytes replaced after the scan hashed them must
    // not be filed under the earlier digest (REQ-3108).
    let current = complete && reader.current && hash != [0; 16];
    if current && let Some(publisher) = publisher {
        crate::cache_writer::queue_archive_value(
            Some(disk_cache::archive_location(archive)),
            hash,
            release,
            source_set.cloned(),
            ArchiveValue::Symbols(index.clone()),
            publisher,
        );
    }
    BuiltSymbols { index, current }
}

/// Salsa tracked query that returns the outside classes an archive's class
/// files name, read from the shared library cache or from every class file
/// of the archive once.
#[salsa::tracked(returns(clone))]
pub fn jar_class_references<'db>(db: &'db dyn Db, jar: JarId<'db>) -> Arc<ClassReferences> {
    let (classes, state) = jar_class_index_view(db, jar);
    if matches!(state, IndexState::Replaced | IndexState::Unreadable) {
        let mut collector = crate::class_references::Collector::default();
        if state == IndexState::Replaced {
            collector.open();
        }
        return Arc::new(collector.finish());
    }
    let archive = Path::new(jar.path(db).as_str());
    let (hash, release) = (jar.hash(db), jar.release(db));
    let source_set = jar.source_set(db);
    if hash != [0; 16]
        && let Some(references) =
            crate::symbol_cache::read_archive_references(&hash, release, source_set.as_deref())
    {
        return Arc::new(references);
    }
    let publisher = (hash != [0; 16])
        .then(|| disk_cache::begin_library_publisher(&default_cache_dir(None)))
        .flatten();
    let mut reader = ClassReader::new(archive, hash);
    let mut collector = crate::class_references::Collector::default();
    let mut complete = true;
    for (binary, entry) in classes.iter() {
        // The build reads every class of the archive, so it gives way to a
        // newer revision between classes.
        db.unwind_if_revision_cancelled();
        collector.declare(binary);
        if entry
            .path()
            .starts_with(crate::jar::BUILTINS_SENTINEL_PREFIX)
        {
            // Kotlin's own built-ins name one another alone.
            if !binary.starts_with("kotlin.") {
                collector.open();
            }
            continue;
        }
        match reader.read(entry.path()) {
            Ok(bytes) => collector.class_file(&bytes),
            Err(_) => complete = false,
        }
    }
    if !reader.current {
        collector.open();
    }
    let references = Arc::new(collector.finish());
    // Bytes replaced after the scan hashed them must not be filed under the
    // earlier digest (REQ-3108).
    if complete
        && reader.current
        && let Some(publisher) = publisher
    {
        crate::cache_writer::queue_archive_value(
            Some(disk_cache::archive_location(archive)),
            hash,
            release,
            source_set.clone(),
            ArchiveValue::References(references.clone()),
            publisher,
        );
    }
    references
}

/// The outside classes the classpath's archives name. A JDK's platform
/// classes name one another alone, so they are left out.
#[salsa::tracked(returns(clone))]
pub fn classpath_class_references(db: &dyn Db, classpath: ClasspathInput) -> Arc<ClassReferences> {
    let archives: Vec<Arc<ClassReferences>> = classpath
        .jars(db)
        .iter()
        .filter(|entry| !entry.jdk_platform)
        .map(|entry| jar_class_references(db, entry.jar_id(db)))
        .collect();
    Arc::new(ClassReferences::joined(archives.iter().map(|a| &**a)))
}

/// The archive index's schema, hashed into its key: bump it when the index
/// an archive yields changes, so stale caches are ignored (REQ-3526).
// v3: `.kotlin_builtins` classes now carry parsed stubs (kind/supertypes).
// v4: jimage indexing keeps named nested/inner classes (`Outer$Inner`),
// only excluding anonymous/local classes (digit after the last '$').
// v5: the encoding moved from `bincode` to `postcard`. The index shape is
// unchanged, but postcard is not self-describing, so a v4 file decodes
// into wrong data instead of failing — and `JarClassIndex::builtins`'
// `#[serde(default)]` cannot rescue it, since postcard has no field names
// on the wire and so no notion of a field being absent.
// v6: `MemberKind::Method` gained `is_vararg` and `KotlinClassInfo` gained
// `companion_object_name`/`is_file_facade`; `JarClassIndex::builtins`
// carries `ClassStub`s, so a v5 index decodes into wrong data.
// v7: `ClassStub` gained `permitted_subclasses`, which a v6 index's
// builtins lack, and a multi-release jar indexes each class at its
// selected version where a v6 index listed `META-INF/versions/` entries
// as classes.
// v8: `ClassStub` gained `field_constants`, which a v7 index's builtins
// lack.
// v9: `MemberKind::Constructor` gained `is_vararg`, so a v8 index's
// builtins decode into wrong data.
// v10: `TypeArg` gained `SuperWildcard`.
// v11: class and member stubs gained `deprecation`, and classes
// `value_based`.
// v12: class and member stubs gained `preview`.
// v13: class stubs gained `documented`.
// v14: class stubs gained `safe_varargs_members`.
// v15: class stubs gained `requires_identity`.
// v16: class stubs gained `unreadable`.
// v17: class stubs gained `is_anonymous` and `profile`, which a v16
// index's builtins lack.
// v18: class stubs gained `processor_support` and `constant_name`.
// v19: class stubs gained `read_notes`, which a v18 index's builtins
// lack.
// v23: class stubs gained `annotation_targets`; 20 to 22 are left to
// other lines of work.
// v24: the key also hashes the stub format version, so a built-ins stub
// layout change needs no bump here.
// v25: a multi-release index ignores `META-INF/versions/N` below 9 and
// reads `Multi-Release` from the manifest's main section alone.
// 26: archive indexes store Kotlin module package parts and klib metadata.
// 28: a Kotlin standard library's index has the `KFunctionN` classes, and a
// composite metadata archive's index holds each source set's klib.
// 29: class indexes use the actual archive or directory snapshot and
// central-directory names; main manifest attributes determine the release.
// 30: incomplete Kotlin module mappings fall back to class scanning.
// 31: validate Kotlin package parts and bound expanded metadata.
pub(crate) const INDEX_SCHEMA_VERSION: u32 = 31;

/// Module and service views include the path (an automatic module can
/// derive its name from it) and the separate content identity. The same
/// metadata read also tells the caller whether to read a directory.
fn entry_fingerprint(archive: &Path, release: Option<u16>) -> (u64, bool) {
    keyed_fingerprint(
        archive,
        release,
        INDEX_SCHEMA_VERSION,
        crate::disk_cache::CACHE_FORMAT_VERSION,
    )
}

/// Fingerprint for the index schema `index_schema` and the stub
/// format `stub_format`. The index embeds
/// `ClassStub`s for Kotlin built-ins, so the stub table's format version is
/// part of the key: a stub layout change leaves every older index unreachable
/// rather than decoding it wrongly.
#[cfg(test)]
fn archive_fingerprint_with(
    archive: &Path,
    release: Option<u16>,
    index_schema: u32,
    stub_format: u32,
) -> u64 {
    keyed_fingerprint(archive, release, index_schema, stub_format).0
}

fn keyed_fingerprint(
    archive: &Path,
    release: Option<u16>,
    index_schema: u32,
    stub_format: u32,
) -> (u64, bool) {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    index_schema.hash(&mut h);
    stub_format.hash(&mut h);
    archive.to_string_lossy().hash(&mut h);
    // Hashed only when set, so an archive read as it is keeps its key.
    if let Some(release) = release {
        release.hash(&mut h);
    }
    let Ok(meta) = std::fs::metadata(archive) else {
        return (h.finish(), false);
    };
    if meta.is_dir() {
        return (h.finish(), true);
    }
    FileStamp::of(&meta).hash(&mut h);
    meta.len().hash(&mut h);
    if let Ok(mtime) = meta.modified()
        && let Ok(dur) = mtime.duration_since(std::time::UNIX_EPOCH)
    {
        dur.as_nanos().hash(&mut h);
    }
    (h.finish(), false)
}

/// Salsa tracked query that builds class indexes for all JARs in a [`ClasspathInput`].
///
/// Depends on `ClasspathInput` so that any change to the classpath automatically
/// invalidates this query and all downstream queries that use it.
#[salsa::tracked(returns(clone))]
pub fn classpath_jar_indexes(db: &dyn Db, classpath: ClasspathInput) -> Arc<[Arc<JarClassIndex>]> {
    let jars = classpath.jars(db);
    jars.iter()
        .map(|entry| jar_class_index(db, entry.jar_id(db)))
        .collect()
}

/// Where a class lives on the classpath: which archive, and the entry path
/// within it. One copy of a class, when several archives hold it (ADR-0571).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClassLocation {
    /// Position of the owning archive in the classpath.
    pub jar_index: u32,
    /// Path of the class entry inside that archive.
    pub class_path: SmolStr,
}

impl ClassLocation {
    /// Whether only a `.kotlin_builtins` resource declares the class, so it
    /// has no class file, and Java source can't name it.
    pub fn is_kotlin_builtin(&self) -> bool {
        self.class_path
            .starts_with(crate::jar::BUILTINS_SENTINEL_PREFIX)
    }
}

/// One lookup map covering the whole classpath, derived from the per-archive
/// indexes.
///
/// The per-archive [`JarClassIndex`] stays the durable artifact — it is keyed on
/// an archive fingerprint and shared by every project on the machine that
/// depends on the same jar. This map is the opposite kind of thing: derived per
/// classpath, cheap to rebuild from indexes that already exist, and discardable
/// at any time.
///
/// It exists because resolution otherwise costs O(archives) per name, and
/// hikaricp carries 91 of them.
#[derive(Default, Debug, PartialEq, Eq)]
pub struct MergedClassIndex {
    classes: FxHashMap<SmolStr, ClassLocation>,
    /// Full binary names by direct package, one entry per class.
    by_package: FxHashMap<SmolStr, Vec<SmolStr>>,
    /// Every package that physically has classes, plus all of its ancestors, so
    /// `p` is present whenever a class exists in `p` *or any subpackage*.
    ///
    /// Without this, "does package `p` exist" is a scan of every FQN in every
    /// archive — `has_package` walked the whole key set once per archive, and
    /// `package_exists` called it 91 times.
    packages: FxHashSet<SmolStr>,
    /// Whether any archive on the classpath indexed anything at all, which is
    /// what the empty package name asks about.
    any_classes: bool,
    /// The later copies of each class more than one archive holds, in
    /// classpath order; the first copy is the one `classes` keeps.
    later_copies: FxHashMap<SmolStr, Vec<ClassLocation>>,
    /// Unmapped archives contribute candidates only when the package is queried.
    unmapped_jars: FxHashSet<u32>,
    kotlin_facades: FxHashMap<SmolStr, Vec<SmolStr>>,
}

impl MergedClassIndex {
    /// Every copy of `fqn`, the first archive's first and the others in
    /// classpath order, so a compilation can read the copy its own classpath
    /// gives first (ADR-0571). Empty when no archive holds it.
    pub fn copies<'a>(&'a self, fqn: &str) -> impl Iterator<Item = &'a ClassLocation> + 'a {
        let later = self.later_copies.get(fqn).map(Vec::as_slice).unwrap_or(&[]);
        self.classes.get(fqn).into_iter().chain(later)
    }

    /// Whether more than one archive holds `fqn`.
    pub fn has_several_copies(&self, fqn: &str) -> bool {
        self.later_copies.contains_key(fqn)
    }

    /// Where `fqn` lives, or `None` if it is on no archive of this classpath.
    ///
    /// A `None` here is a complete answer, not a hint to go looking: absence
    /// from this map *is* absence from the classpath, which is the negative
    /// caching the per-archive scan could never provide.
    pub fn location(&self, fqn: &str) -> Option<&ClassLocation> {
        self.classes.get(fqn)
    }

    /// Whether any class lives in `package` or one of its subpackages. The empty
    /// package asks whether the classpath indexed anything at all.
    pub fn has_package(&self, package: &str) -> bool {
        if package.is_empty() {
            return self.any_classes;
        }
        self.packages.contains(package)
    }

    /// Simple names declared directly in `package`, sorted for deterministic
    /// facade selection. A module import can visit many packages at once.
    pub fn classes_in_package(&self, package: &str) -> Vec<&str> {
        let Some(children) = self.by_package.get(package) else {
            return Vec::new();
        };
        let mut names: Vec<_> = children
            .iter()
            .map(SmolStr::as_str)
            .map(|name| name.rsplit_once('.').map_or(name, |(_, simple)| simple))
            .filter(|name| !name.is_empty())
            .collect();
        names.sort_unstable();
        names
    }

    /// Whether a Kotlin package may contain a facade, including a package
    /// named by module metadata whose JVM facade lives in another package.
    pub fn may_have_kotlin_facades(&self, package: &str) -> bool {
        self.kotlin_facades.contains_key(package)
            || (!self.unmapped_jars.is_empty() && self.by_package.contains_key(package))
    }

    /// Full JVM names of the classes of Kotlin `package` that may be file
    /// facades or multi-file parts, sorted: those the archives'
    /// `.kotlin_module` files name, and every class of `package` that an
    /// archive with no module file holds first, since only reading it tells.
    pub fn kotlin_facade_candidates(&self, package: &str) -> Vec<&str> {
        let mut names: Vec<_> = self
            .kotlin_facades
            .get(package)
            .into_iter()
            .flatten()
            .map(SmolStr::as_str)
            .collect();
        if !self.unmapped_jars.is_empty() {
            names.extend(
                self.by_package
                    .get(package)
                    .into_iter()
                    .flatten()
                    .filter_map(|name| {
                        let loc = self.classes.get(name)?;
                        self.unmapped_jars
                            .contains(&loc.jar_index)
                            .then_some(name.as_str())
                    }),
            );
            names.sort_unstable();
        }
        names
    }

    fn index_facades(&mut self, jar_index: u32, index: &JarClassIndex) {
        let mut record = |fqn: &str, declared_package: Option<&str>| {
            if self
                .classes
                .get(fqn)
                .is_some_and(|location| location.jar_index == jar_index)
            {
                let package =
                    declared_package.unwrap_or_else(|| fqn.rsplit_once('.').map_or("", |(p, _)| p));
                self.kotlin_facades
                    .entry(SmolStr::new(package))
                    .or_default()
                    .push(SmolStr::new(fqn));
            }
        };
        if let Some(module) = index.kotlin_module() {
            for package in module.packages.keys() {
                for fqn in module.facade_classes(package) {
                    record(fqn, Some(package));
                }
            }
            for fqn in index.builtin_facades() {
                record(fqn, None);
            }
        } else {
            self.unmapped_jars.insert(jar_index);
        }
    }

    /// Every class on the classpath by its dotted name, nested classes
    /// included, in no fixed order.
    pub fn classes(&self) -> impl Iterator<Item = &str> {
        self.classes.keys().map(SmolStr::as_str)
    }

    /// Every package that holds a class or a subpackage, in no fixed order.
    pub fn packages(&self) -> impl Iterator<Item = &str> {
        self.packages.iter().map(SmolStr::as_str)
    }

    /// Number of distinct classes reachable on the classpath.
    pub fn len(&self) -> usize {
        self.classes.len()
    }

    /// Whether the classpath resolves no classes at all.
    pub fn is_empty(&self) -> bool {
        self.classes.is_empty()
    }

    /// Record `fqn` as living in archive `jar_index` at `class_path`: the
    /// first archive that claims it is its first copy, and a later one is
    /// recorded as another copy.
    fn insert(&mut self, fqn: &str, jar_index: u32, class_path: &str) {
        self.any_classes = true;
        // First archive wins, which is exactly JVM classpath shadowing: an
        // earlier entry hides a same-named class in a later one.
        let std::collections::hash_map::Entry::Vacant(slot) = self.classes.entry(SmolStr::new(fqn))
        else {
            self.later_copies
                .entry(SmolStr::new(fqn))
                .or_default()
                .push(ClassLocation {
                    jar_index,
                    class_path: SmolStr::new(class_path),
                });
            return;
        };
        let name = slot.key().clone();
        slot.insert(ClassLocation {
            jar_index,
            class_path: SmolStr::new(class_path),
        });
        let package = fqn.rsplit_once('.').map_or("", |(package, _)| package);
        self.by_package
            .entry(SmolStr::new(package))
            .or_default()
            .push(name);
        // A class `a.b.C` makes `a.b` exist, and `a` exist by way of a
        // subpackage. Walking the dots here is what turns `package_exists` from
        // a scan into a hash lookup.
        let mut end = package.len();
        while end > 0 {
            let prefix = &package[..end];
            if !self.packages.insert(SmolStr::new(prefix)) {
                // This prefix was already recorded, so all of its ancestors were
                // too — every insert walks the whole chain.
                return;
            }
            match prefix.rfind('.') {
                Some(dot) => end = dot,
                None => return,
            }
        }
    }
}

/// Salsa tracked query building the merged classpath lookup map.
///
/// Keyed on [`ClasspathInput`], so changing the classpath invalidates it and
/// everything downstream. Building it merges per-archive indexes that are
/// already built and memoized — it never re-indexes an archive.
#[salsa::tracked(returns(clone))]
pub fn classpath_class_index(db: &dyn Db, classpath: ClasspathInput) -> Arc<MergedClassIndex> {
    // Each archive's index is read through its query, so this one depends on
    // every archive whether or not the merged map comes from the memo below.
    let indexes: Arc<[_]> = classpath
        .jars(db)
        .iter()
        .map(|entry| IndexIdentity(jar_class_index(db, entry.jar_id(db))))
        .collect();
    static MEMO: LazyLock<ArchiveMemo<Arc<[IndexIdentity]>, Arc<MergedClassIndex>>> =
        LazyLock::new(|| ArchiveMemo::new(32));
    MEMO.get_or_init(Arc::clone(&indexes), || {
        let mut merged = MergedClassIndex::default();
        for (jar_index, identity) in indexes.iter().enumerate() {
            let index = &identity.0;
            for (fqn, class_entry) in index.iter() {
                merged.insert(fqn, jar_index as u32, class_entry.path());
            }
            merged.index_facades(jar_index as u32, index);
        }
        for names in merged.kotlin_facades.values_mut() {
            names.sort_unstable();
            names.dedup();
        }
        Arc::new(merged)
    })
}

/// Identity of one actual archive index. Keeping its Arc in the key ensures
/// that its address is never reused while the merged or source-set view is
/// still cached. The requested content hash alone would also identify an
/// index returned transiently after the archive was replaced.
#[derive(Clone)]
struct IndexIdentity(Arc<JarClassIndex>);

impl PartialEq for IndexIdentity {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl Eq for IndexIdentity {}

impl std::hash::Hash for IndexIdentity {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        std::hash::Hash::hash(&Arc::as_ptr(&self.0), state);
    }
}

/// The class files of one classpath entry: its archive opened, with its
/// central directory read, on the first class read and kept for the rest.
/// A class is named by its path within the archive: `java/lang/String.class`
/// for a JAR, `/java.base/java/lang/String.class` for a jimage.
struct ClassReader<'a> {
    path: &'a Path,
    expected: [u8; 16],
    /// Whether every file read so far belonged to the requested identity.
    current: bool,
    source: Option<ClassSource>,
}

enum ClassSource {
    JImage(Arc<crate::jimage::JImage>),
    Jar(Box<JarReader<crate::jar::JarBytes>>, Option<ContentHash>),
    /// A class directory snapshot can verify each class by its own bytes.
    Directory(Option<Arc<DirectorySnapshot>>),
}

type DirectoryFiles = FxHashMap<String, ContentHash>;

struct DirectorySnapshot {
    identity: ContentHash,
    files: DirectoryFiles,
}

fn directory_snapshot(
    path: &Path,
    expected: [u8; 16],
    probe: Option<(&str, ContentHash)>,
) -> std::io::Result<Arc<DirectorySnapshot>> {
    type Slot = Arc<parking_lot::Mutex<Option<Arc<DirectorySnapshot>>>>;
    static SNAPSHOTS: LazyLock<ArchiveMemo<(PathBuf, [u8; 16]), Slot>> =
        LazyLock::new(|| ArchiveMemo::new(64));
    let read = || -> std::io::Result<Arc<DirectorySnapshot>> {
        #[cfg(test)]
        tests::SNAPSHOT_READS.set(tests::SNAPSHOT_READS.get() + 1);
        let (identity, entries) = ContentHash::class_directory_snapshot(path)?;
        Ok(Arc::new(DirectorySnapshot {
            identity,
            files: entries.into_iter().collect(),
        }))
    };
    if expected == [0; 16] {
        return read();
    }
    let slot = SNAPSHOTS.get_or_init((path.to_owned(), expected), Arc::default);
    let mut observed = slot.lock();
    // A replacement snapshot can reject further reads of the same files
    // without walking the tree for each class. A changed probe or an
    // index request rechecks the tree. Only a matching identity admits it.
    if let Some(snapshot) = observed.as_ref()
        && (matches_identity(expected, Some(snapshot.identity))
            || probe.is_some_and(|(file, hash)| snapshot.files.get(file) == Some(&hash)))
    {
        return Ok(Arc::clone(snapshot));
    }
    let snapshot = read()?;
    *observed = Some(Arc::clone(&snapshot));
    Ok(snapshot)
}

impl<'a> ClassReader<'a> {
    fn new(path: &'a Path, expected: [u8; 16]) -> Self {
        ClassReader {
            path,
            expected,
            current: true,
            source: None,
        }
    }

    /// Open the entry and record the actual archive identity. A path named
    /// `modules` can also be an ordinary class directory.
    fn open(path: &Path, expected: [u8; 16]) -> Result<ClassSource, ReadError> {
        if is_jimage_path(path) {
            return match crate::jimage::JImage::open_for_hash(path, expected) {
                Ok(image) => Ok(ClassSource::JImage(image)),
                Err(_) if path.is_dir() => Ok(ClassSource::Directory(None)),
                Err(error) => Err(ReadError::Jdk(error.into())),
            };
        }
        let archive = if expected == [0; 16] {
            JarReader::from_path(path).map(|archive| (archive, None))
        } else {
            JarReader::from_path_identified(path)
        };
        match archive {
            Ok((jar, identity)) => Ok(ClassSource::Jar(Box::new(jar), identity)),
            Err(_) if path.is_dir() => Ok(ClassSource::Directory(None)),
            Err(e) => Err(ReadError::Jar(e)),
        }
    }

    /// The bytes of the class file at `class_path`. Cache admission uses
    /// the identity of the open archive, or the directory's per-class hash,
    /// so a different version can be observed but never published as the old one.
    fn read(&mut self, class_path: &str) -> Result<Vec<u8>, ReadError> {
        if self.source.is_none() {
            self.source = Some(Self::open(self.path, self.expected)?);
        }
        match self.source.as_mut() {
            Some(ClassSource::JImage(image)) => {
                self.current &=
                    self.expected == [0; 16] || image.identity().as_bytes() == &self.expected;
                image
                    .read(class_path)
                    .map_err(|error| ReadError::Jdk(error.into()))
            }
            Some(ClassSource::Jar(jar, identity)) => {
                self.current &=
                    self.expected == [0; 16] || matches_identity(self.expected, *identity);
                jar.read_class_bytes(class_path).map_err(ReadError::Jar)
            }
            Some(ClassSource::Directory(files)) => {
                if !Path::new(class_path)
                    .components()
                    .all(|part| matches!(part, std::path::Component::Normal(_)))
                {
                    return Err(ReadError::Io(std::io::Error::new(
                        std::io::ErrorKind::InvalidInput,
                        "class entry is outside the directory",
                    )));
                }
                let file = File::open(self.path.join(class_path))?;
                let bytes =
                    read_bounded(file, MAX_ENTRY_BYTES, "class file").map_err(ReadError::Jar)?;
                if self.current && self.expected != [0; 16] {
                    let hash = ContentHash::of_bytes(&bytes);
                    // Generated files carry their own digest. Only a
                    // directory identity needs a tree snapshot.
                    if hash.as_bytes() != &self.expected {
                        if files.is_none() {
                            *files = directory_snapshot(
                                self.path,
                                self.expected,
                                Some((class_path, hash)),
                            )
                            .inspect_err(|error| {
                                tracing::debug!(
                                    "could not verify class directory {}: {error}",
                                    self.path.display()
                                );
                            })
                            .ok();
                        }
                        self.current = files.as_ref().is_some_and(|snapshot| {
                            matches_identity(self.expected, Some(snapshot.identity))
                                && snapshot.files.get(class_path) == Some(&hash)
                        });
                    }
                }
                Ok(bytes)
            }
            None => Err(ReadError::Io(std::io::Error::other(
                "class reader did not open a source",
            ))),
        }
    }
}

fn is_jimage_path(path: &Path) -> bool {
    path.file_name()
        .and_then(|n| n.to_str())
        .map(|n| n == "modules")
        .unwrap_or(false)
}

/// The `lib/ct.sym` beside a JDK runtime image `jdk_image`, when it serves Java
/// release `release`, which is where `javac --release` reads the JDK from.
/// `None` when the JDK has no `ct.sym` or the release is newer than it holds;
/// the image itself is then the only view.
pub fn jdk_release_view(jdk_image: &Path, release: u16) -> Option<PathBuf> {
    let ct_sym = jdk_image.parent()?.join("ct.sym");
    (!index_from_path(&ct_sym, Some(release)).is_empty()).then_some(ct_sym)
}

/// Whether the JDK that classpath entry `entry` serves has the class `fqn`
/// at Java release `release`, as `javac --release` sees it (ADR-0405): the
/// entry is the runtime image or `ct.sym`, and the answer comes from
/// `ct.sym`'s index at that release. For the runtime image, the `ct.sym` is
/// the one `classpath` holds beside it, which the bootstrap adds for every
/// release a compilation names, else the one [`jdk_release_view`] finds
/// beside the image, as for a compilation whose preview toolchain the pool
/// holds no `ct.sym` for. Only the signature archive's hash identifies
/// its contents. `None` when the entry isn't a JDK or no
/// `ct.sym` serves the release, so the caller keeps the class.
pub fn jdk_has_class_at(
    entry: &vlie_salsa::JarEntry,
    classpath: &[vlie_salsa::JarEntry],
    release: u16,
    fqn: &str,
) -> Option<bool> {
    let index = if crate::jar::is_ct_sym_path(&entry.path) {
        cached_jar_class_index(&entry.path, entry.hash, Some(release))
    } else if entry.jdk_platform {
        let dir = entry.path.parent()?;
        match classpath
            .iter()
            .find(|jar| crate::jar::is_ct_sym_path(&jar.path) && jar.path.parent() == Some(dir))
        {
            Some(jar) => cached_jar_class_index(&jar.path, jar.hash, Some(release)),
            None => index_from_path(&dir.join("ct.sym"), Some(release)),
        }
    } else {
        return None;
    };
    (!index.is_empty()).then(|| index.contains(fqn))
}

/// Index a class *directory* — a classpath entry that is a tree of `.class`
/// files rather than an archive.
///
/// A JVM classpath entry may be either, and build tools use the directory form
/// routinely: Gradle puts a version catalog's generated accessors in
/// `dependencies-accessors/<hash>/classes/` with no JAR anywhere, and a project
/// dependency's own `build/classes/java/main` reaches downstream modules the
/// same way. `a/b/C.class` maps to the FQN `a.b.C`, exactly as the equivalent
/// ZIP entry name would.
fn build_directory_index(
    root: &Path,
    hash: [u8; 16],
) -> std::io::Result<(JarClassIndex, Option<ContentHash>)> {
    let snapshot = directory_snapshot(root, hash, None)?;
    let mut index = JarClassIndex::default();
    for rel in snapshot.files.keys() {
        if classpath_service_name(rel).is_none()
            && let Some(stem) = rel.strip_suffix(".class")
        {
            // The index owns its path while the snapshot serves class reads.
            index.insert(stem.replace('/', "."), rel.clone());
        }
    }
    Ok((index, Some(snapshot.identity)))
}

/// Error type for reading class bytes.
#[derive(Debug, thiserror::Error)]
pub enum ReadError {
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("JAR read error: {0}")]
    Jar(JarReadError),
    #[error("JDK read error: {0}")]
    Jdk(crate::jdk::JdkError),
}

/// Ergonomic trait extending [`Db`] with stub query access.
pub trait StubDb: Db {
    fn lookup_class_stub<'db>(
        &'db self,
        jar: JarId<'db>,
        class_path: InternedPath<'db>,
    ) -> Option<Arc<ClassStub>>;
    fn jar_class_index<'db>(&'db self, jar: JarId<'db>) -> Arc<JarClassIndex>;
    fn classpath_jar_indexes(&self, classpath: ClasspathInput) -> Arc<[Arc<JarClassIndex>]>;
}

impl<T> StubDb for T
where
    T: Db,
{
    fn lookup_class_stub<'db>(
        &'db self,
        jar: JarId<'db>,
        class_path: InternedPath<'db>,
    ) -> Option<Arc<ClassStub>> {
        lookup_class_stub(self, jar, class_path)
    }

    fn jar_class_index<'db>(&'db self, jar: JarId<'db>) -> Arc<JarClassIndex> {
        jar_class_index(self, jar)
    }

    fn classpath_jar_indexes(&self, classpath: ClasspathInput) -> Arc<[Arc<JarClassIndex>]> {
        classpath_jar_indexes(self, classpath)
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::io::{Cursor, Write};
    use tempfile::TempDir;
    use vlie_salsa::{JarEntry, VlieDatabase};

    #[test]
    fn a_class_file_belongs_where_its_path_names_it_exactly() {
        let names = |archive: &str, entry, fqn| path_names_class(Path::new(archive), entry, fqn);
        for (archive, entry, fqn) in [
            ("a.jar", "p/Good.class", "p.Good"),
            ("a.jar", "Good.class", "Good"),
            ("a.jar", "p/Outer$Inner.class", "p.Outer$Inner"),
            ("a.jar", "META-INF/versions/11/p/Good.class", "p.Good"),
            (
                "lib/modules",
                "/java.base/java/lang/Object.class",
                "java.lang.Object",
            ),
            (
                "lib/ct.sym",
                "MNOP/java.base/java/lang/Object.sig",
                "java.lang.Object",
            ),
            ("lib/ct.sym", "678/java/io/File.sig", "java.io.File"),
        ] {
            assert!(names(archive, entry, fqn), "{archive}!{entry} holds {fqn}");
        }
        for (archive, entry, fqn) in [
            ("a.jar", "p/Other.class", "p.Good"),
            // The unnamed package's class under a package directory.
            ("a.jar", "p/Other.class", "Other"),
            // A package whose name ends as the path does.
            ("a.jar", "a/p/Good.class", "p.Good"),
            ("a.jar", "p/Good.class", "a.p.Good"),
            ("a.jar", "META-INF/versions/11/a/p/Good.class", "p.Good"),
            (
                "lib/modules",
                "/java.base/java/lang/Object.class",
                "lang.Object",
            ),
        ] {
            assert!(
                !names(archive, entry, fqn),
                "{archive}!{entry} holds no {fqn}"
            );
        }
    }

    /// Eviction takes an archive only when nothing has read any of its
    /// classes, in whichever shard, for the given time.
    /// A class file of the binary name `name` that holds nothing else, so
    /// its parses are counted apart from every other test's.
    pub(crate) fn minimal_class(name: &str) -> Vec<u8> {
        let utf8 = |s: &str| {
            let mut e = vec![1];
            e.extend((s.len() as u16).to_be_bytes());
            e.extend(s.as_bytes());
            e
        };
        let mut out = vec![0xCA, 0xFE, 0xBA, 0xBE, 0, 0, 0, 65, 0, 5];
        out.extend(utf8(name));
        out.extend([7, 0, 1]);
        out.extend(utf8("java/lang/Object"));
        out.extend([7, 0, 3]);
        // `public super`, this class, its superclass, and no interface,
        // field, method or attribute.
        out.extend([0, 0x21, 0, 2, 0, 4, 0, 0, 0, 0, 0, 0, 0, 0]);
        out
    }

    /// A jar of `classes` and a manifest unique to `dir`, so no earlier run
    /// cached it, with its content hash.
    pub(crate) fn jar_of_classes(dir: &Path, classes: &[(&str, &[u8])]) -> (PathBuf, [u8; 16]) {
        let path = dir.join("lib.jar");
        let mut zip = zip::ZipWriter::new(std::fs::File::create(&path).unwrap());
        let options = zip::write::SimpleFileOptions::default();
        for (name, bytes) in classes {
            zip.start_file(*name, options).unwrap();
            zip.write_all(bytes).unwrap();
        }
        zip.start_file("META-INF/unique", options).unwrap();
        zip.write_all(dir.as_os_str().as_encoded_bytes()).unwrap();
        zip.finish().unwrap();
        let hash = *vlie_common::ContentHash::of_archive(&path)
            .unwrap()
            .as_bytes();
        (path, hash)
    }

    thread_local! {
        pub(super) static SNAPSHOT_READS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    }

    #[test]
    fn generated_class_hash_skips_directory_snapshot_and_caches_the_stub() {
        let tmp = TempDir::new().unwrap();
        let name = format!(
            "Generated{}",
            tmp.path()
                .file_name()
                .unwrap()
                .to_string_lossy()
                .trim_start_matches('.')
        );
        let class = format!("{name}.class");
        let bytes = minimal_class(&name);
        std::fs::write(tmp.path().join(&class), &bytes).unwrap();
        let hash = *ContentHash::of_bytes(&bytes).as_bytes();
        let path = tmp.path().to_string_lossy();
        SNAPSHOT_READS.set(0);
        let stub = load_class_stub_cached(&path, hash, &class).unwrap();
        let again = load_class_stub_cached(&path, hash, &class).unwrap();
        assert_eq!(SNAPSHOT_READS.get(), 0);
        assert!(Arc::ptr_eq(&stub, &again));
    }

    #[test]
    fn stale_directory_reads_verify_one_tree_without_publishing() {
        let tmp = TempDir::new().unwrap();
        let root = tmp.path();
        let names = ["A.class", "B.class"];
        for name in names {
            std::fs::write(root.join(name), root.as_os_str().as_encoded_bytes()).unwrap();
        }
        let hash = *ContentHash::of_classpath_entry(root).unwrap().as_bytes();
        std::fs::write(root.join(names[0]), b"replacement").unwrap();
        SNAPSHOT_READS.set(0);
        for name in names {
            let mut reader = ClassReader::new(root, hash);
            reader.read(name).unwrap();
            assert!(!reader.current);
        }
        assert_eq!(SNAPSHOT_READS.get(), 1);
        std::fs::write(root.join(names[0]), root.as_os_str().as_encoded_bytes()).unwrap();
        let mut reader = ClassReader::new(root, hash);
        reader.read(names[0]).unwrap();
        assert!(reader.current);
    }

    #[test]
    fn runtime_images_skip_zip_metadata_reads() {
        let tmp = TempDir::new().unwrap();
        let image = tmp.path().join("modules");
        std::fs::write(&image, b"runtime image").unwrap();
        let hash = crate::archive_version_fingerprint(&image);
        crate::jar::OPENS.set(0);
        for _ in 0..2 {
            assert!(jar_module_once(&image, hash, None).is_none());
            assert!(services_once(&image, hash).is_empty());
        }
        assert_eq!(crate::jar::OPENS.get(), 0);
    }

    #[test]
    fn proven_absent_module_uses_one_archive_read() {
        let tmp = TempDir::new().unwrap();
        let (path, hash) = jar_of_classes(
            tmp.path(),
            &[(
                "META-INF/MANIFEST.MF",
                b"Manifest-Version: 1.0\nAutomatic-Module-Name: invalid.name.\n",
            )],
        );
        crate::jar::OPENS.set(0);
        for _ in 0..2 {
            assert!(jar_module_once(&path, hash, None).is_none());
        }
        assert_eq!(crate::jar::OPENS.get(), 1);
    }

    #[test]
    fn unreadable_inputs_do_not_invent_external_references() {
        let tmp = TempDir::new().unwrap();
        let db = VlieDatabase::new();
        let key = crate::top_level_class_key("external/Other");
        let missing = JarEntry::new(tmp.path().join("missing.jar"), [1; 16]);
        assert!(!jar_class_references(&db, missing.jar_id(&db)).may_name(key));
        let (path, hash) = jar_of_classes(tmp.path(), &[("Bad.class", b"bad")]);
        let mut bytes = std::fs::read(&path).unwrap();
        bytes[0] = 0; // unreadable local header, unchanged directory
        std::fs::write(&path, bytes).unwrap();
        let bad = JarEntry::new(path, hash);
        assert!(!jar_class_references(&db, bad.jar_id(&db)).may_name(key));
    }

    #[test]
    fn transient_index_failures_share_the_warning_for_one_path() {
        let tmp = TempDir::new().unwrap();
        let path = tmp.path().join("unreadable.jar");
        let first = build_archive_index(&path, [1; 16], None);
        let second = build_archive_index(&path, [1; 16], None);
        assert!(!first.current && !second.current);
        let first = first.failure.unwrap();
        let second = second.failure.unwrap();
        assert!(Arc::ptr_eq(&first, &second));
        assert!(first.told.is_first());
        assert!(!second.told.is_first());
    }

    #[test]
    fn kotlin_presence_in_a_multi_release_jar_is_keyed_by_release() {
        let _lease = crate::open_stub_cache();
        let tmp = TempDir::new().unwrap();
        let base = minimal_class("release/Presence");
        let mut kotlin = base.clone();
        kotlin.extend_from_slice(b"Lkotlin/Metadata;");
        let (path, hash) = jar_of_classes(
            tmp.path(),
            &[
                (
                    "META-INF/MANIFEST.MF",
                    b"Manifest-Version: 1.0\nMulti-Release: true\n",
                ),
                ("release/Presence.class", &base),
                ("META-INF/versions/11/release/Presence.class", &kotlin),
            ],
        );
        let db = VlieDatabase::new();
        let at_eight = JarEntry::at_release(path.clone(), hash, 8).jar_id(&db);
        let at_eleven = JarEntry::at_release(path, hash, 11).jar_id(&db);
        assert!(!jar_may_hold_callables(&db, at_eight));
        crate::cache_writer::flush(None);
        assert!(jar_may_hold_callables(&db, at_eleven));
    }

    #[test]
    fn replacement_bytes_never_fill_the_stub_cache_for_the_old_archive() {
        let tmp = TempDir::new().unwrap();
        let class_path = "replacement/CacheIdentity.class";
        let original = minimal_class("replacement/CacheIdentity");
        let (archive, old_hash) = jar_of_classes(tmp.path(), &[(class_path, &original)]);
        let old_archive = std::fs::read(&archive).unwrap();
        let mut replacement = original;
        replacement[7] = 66;
        let (_, new_hash) = jar_of_classes(tmp.path(), &[(class_path, &replacement)]);
        assert_ne!(old_hash, new_hash);

        // Even a missing first entry establishes the open JAR's identity.
        let mut reader = ClassReader::new(&archive, old_hash);
        assert!(matches!(
            reader.read("Missing.class"),
            Err(ReadError::Jar(JarReadError::EntryNotFound(_)))
        ));
        assert!(!reader.current);
        assert_eq!(reader.read(class_path).unwrap(), replacement);
        assert!(!reader.current);
        drop(reader);

        let path = archive.to_string_lossy();
        let observed = load_class_stub_cached(&path, old_hash, class_path).unwrap();
        assert_eq!(observed.read_notes.major, 66);
        assert!(stub_memo().get(old_hash, class_path).is_none());

        std::fs::write(&archive, old_archive).unwrap();
        let restored = load_class_stub_cached(&path, old_hash, class_path).unwrap();
        assert_eq!(restored.read_notes.major, 65);
    }

    #[test]
    fn replacement_directory_bytes_never_fill_the_stub_cache_for_the_old_tree() {
        let tmp = TempDir::new().unwrap();
        let class_path = "DirectoryCacheIdentity.class";
        let original = minimal_class("DirectoryCacheIdentity");
        let class = tmp.path().join(class_path);
        std::fs::write(&class, &original).unwrap();
        let old_hash = *vlie_common::ContentHash::of_classpath_entry(tmp.path())
            .unwrap()
            .as_bytes();
        let mut replacement = original.clone();
        replacement[7] = 66;
        std::fs::write(&class, &replacement).unwrap();
        let path = tmp.path().to_string_lossy();
        assert_eq!(
            load_class_stub_cached(&path, old_hash, class_path)
                .unwrap()
                .read_notes
                .major,
            66
        );
        assert!(stub_memo().get(old_hash, class_path).is_none());
        std::fs::write(&class, &original).unwrap();
        assert_eq!(
            load_class_stub_cached(&path, old_hash, class_path)
                .unwrap()
                .read_notes
                .major,
            65
        );
    }

    #[test]
    fn replacement_index_keeps_class_reference_facts_conservative() {
        let tmp = TempDir::new().unwrap();
        let (archive, old_hash) = unique_jar(tmp.path(), &["replacement/Original.class"]);
        unique_jar(tmp.path(), &["replacement/Changed.class"]);
        let db = VlieDatabase::new();
        let entry = JarEntry::new(archive, old_hash);
        let references = jar_class_references(&db, entry.jar_id(&db));
        assert!(references.may_name(crate::top_level_class_key("external/Other")));
    }

    #[test]
    fn source_set_keys_keep_their_archive_index_alive_and_distinct() {
        let memo = ArchiveMemo::new(3);
        let index = Arc::new(JarClassIndex::default());
        let retained = Arc::downgrade(&index);
        let key = |index, name: &str| (IndexIdentity(index), SmolStr::new(name));
        let common = key(index.clone(), "commonMain");
        assert_eq!(memo.get_or_init(common.clone(), || 1), 1);
        assert_eq!(memo.get_or_init(common, || 2), 1);
        assert_eq!(memo.get_or_init(key(index, "jvmMain"), || 3), 3);

        // Equal contents in a new allocation must not reuse a transient view.
        let other = key(Arc::new(JarClassIndex::default()), "commonMain");
        assert_eq!(memo.get_or_init(other, || 4), 4);
        assert!(retained.upgrade().is_some());
        drop(memo);
        assert!(retained.upgrade().is_none());
    }

    #[test]
    fn replacement_index_never_fills_the_merged_cache_for_the_old_archive() {
        let tmp = TempDir::new().unwrap();
        let (archive, old_hash) = unique_jar(tmp.path(), &["replacement/Original.class"]);
        let old_archive = std::fs::read(&archive).unwrap();
        let (_, new_hash) = unique_jar(tmp.path(), &["replacement/Changed.class"]);
        assert_ne!(old_hash, new_hash);
        let entry = JarEntry::new(archive.clone(), old_hash);
        let first = VlieDatabase::new();
        let classpath = ClasspathInput::new(&first, Arc::from([entry.clone()]));
        let index = classpath_class_index(&first, classpath);
        assert!(index.location("replacement.Changed").is_some());
        assert!(index.location("replacement.Original").is_none());

        std::fs::write(&archive, old_archive).unwrap();
        let second = VlieDatabase::new();
        let classpath = ClasspathInput::new(&second, Arc::from([entry]));
        let index = classpath_class_index(&second, classpath);
        assert!(index.location("replacement.Original").is_some());
        assert!(index.location("replacement.Changed").is_none());
    }

    /// Two isolated Salsa databases share the process's immutable stub memo.
    #[test]
    fn separate_databases_share_jar_and_jdk_stubs() {
        let tmp = TempDir::new().unwrap();
        let bytes = minimal_class("shared/SessionStub");
        let (path, hash) = jar_of_classes(tmp.path(), &[("shared/SessionStub.class", &bytes)]);
        let jar = JarEntry::new(path, hash);
        let first = VlieDatabase::new();
        let second = VlieDatabase::new();
        let lookup = |db: &VlieDatabase, entry: &JarEntry, path: &str| {
            lookup_class_stub(
                db,
                entry.jar_id(db),
                InternedPath::new(db, SmolStr::from(path)),
            )
            .unwrap()
        };
        let barrier = std::sync::Barrier::new(2);
        let (first_stub, second_stub) = std::thread::scope(|scope| {
            let first = scope.spawn(|| {
                let db = VlieDatabase::new();
                barrier.wait();
                lookup(&db, &jar, "shared/SessionStub.class")
            });
            let second = scope.spawn(|| {
                let db = VlieDatabase::new();
                barrier.wait();
                lookup(&db, &jar, "shared/SessionStub.class")
            });
            (first.join().unwrap(), second.join().unwrap())
        });
        assert!(Arc::ptr_eq(&first_stub, &second_stub));
        assert_eq!(crate::class_parser::parse_counts::of(&bytes), 1);
        let jdk = crate::jdk_jar_entry();
        if vlie_common::testing::lacks("JDK", jdk.is_some()) {
            return;
        }
        if let Some(jdk) = jdk {
            let index = jar_class_index(&first, jdk.jar_id(&first));
            // Use the entry path of a platform class from the platform's own index.
            let class_path = index.class_path_for("java.lang.CharSequence").unwrap();
            let bytes = crate::read_jdk_class(&crate::detect_jdk(), class_path).unwrap();
            let before = crate::class_parser::parse_counts::of(&bytes);
            let first_stub = lookup(&first, jdk, class_path);
            let parsed = crate::class_parser::parse_counts::of(&bytes);
            let second_stub = lookup(&second, jdk, class_path);
            assert!(parsed <= before + 1);
            assert_eq!(crate::class_parser::parse_counts::of(&bytes), parsed);
            assert!(Arc::ptr_eq(&first_stub, &second_stub));
        }
    }

    /// REQ-3125: indexing an archive, by a `jar_class_index` query or by the
    /// classpath prefetch, reads entry names and parses no class file; a
    /// lookup parses exactly the one class it names.
    #[test]
    fn untouched_class_entries_are_never_parsed() {
        use crate::class_parser::parse_counts::of as parses;
        // Parses are counted by content, so no other test may hold these names.
        let classes: Vec<(String, Vec<u8>)> = ["A", "B", "C"]
            .iter()
            .map(|name| {
                (
                    format!("lazy/Counted{name}.class"),
                    minimal_class(&format!("lazy/Counted{name}")),
                )
            })
            .collect();
        let jar_classes: Vec<(&str, &[u8])> = classes
            .iter()
            .map(|(name, bytes)| (name.as_str(), bytes.as_slice()))
            .collect();
        let total = |classes: &[(String, Vec<u8>)]| {
            classes
                .iter()
                .map(|(_, bytes)| parses(bytes))
                .sum::<usize>()
        };

        let tmp = TempDir::new().unwrap();
        let (path, hash) = jar_of_classes(tmp.path(), &jar_classes);
        let db = VlieDatabase::new();
        let jar = JarEntry::new(path, hash).jar_id(&db);
        let index = jar_class_index(&db, jar);
        assert!(index.contains("lazy.CountedA") && index.contains("lazy.CountedC"));
        assert_eq!(total(&classes), 0);

        let looked_up = lookup_class_stub(
            &db,
            jar,
            InternedPath::new(&db, SmolStr::from("lazy/CountedB.class")),
        );
        assert!(looked_up.is_some());
        assert_eq!(parses(&classes[1].1), 1);
        assert_eq!(total(&classes), 1);
    }

    /// REQ-3125: the classpath prefetch indexes an archive and parses no
    /// class file of it.
    #[test]
    fn the_prefetch_parses_no_class_entry() {
        use crate::class_parser::parse_counts::of as parses;
        let classes: Vec<Vec<u8>> = ["A", "B"]
            .iter()
            .map(|name| minimal_class(&format!("prefetched/Counted{name}")))
            .collect();
        let tmp = TempDir::new().unwrap();
        let (path, hash) = jar_of_classes(
            tmp.path(),
            &[
                ("prefetched/A.class", &classes[0]),
                ("prefetched/B.class", &classes[1]),
            ],
        );
        let builds = index_builds().class_indexes;
        crate::prefetch::prefetch_archives(vec![JarEntry::new(path, hash)], 2).join();
        assert!(index_builds().class_indexes > builds);
        assert_eq!(classes.iter().map(|bytes| parses(bytes)).sum::<usize>(), 0);
    }

    thread_local! {
        pub(super) static FALLBACK_HASH_LOOKUPS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    }

    #[test]
    fn release_lookups_reuse_the_classpath_or_fallback_hash() {
        let tmp = TempDir::new().unwrap();
        let path = tmp.path().join("ct.sym");
        let image = JarEntry::new(tmp.path().join("modules"), [1; 16]);
        let write = |name| {
            let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
            zip.start_file(
                format!("78/p/{name}.sig"),
                zip::write::SimpleFileOptions::default(),
            )
            .unwrap();
            let bytes = zip.finish().unwrap().into_inner();
            std::fs::write(&path, &bytes).unwrap();
            *vlie_common::ContentHash::of_archive_bytes(&bytes).as_bytes()
        };
        let entry = JarEntry::at_release(path.clone(), write("One"), 8);
        FALLBACK_HASH_LOOKUPS.set(0);
        for release in [7, 8] {
            assert_eq!(jdk_has_class_at(&entry, &[], release, "p.One"), Some(true));
            assert_eq!(
                jdk_has_class_at(&image, std::slice::from_ref(&entry), release, "p.One"),
                Some(true)
            );
        }
        assert_eq!(FALLBACK_HASH_LOOKUPS.get(), 0);
        assert_eq!(jdk_release_view(&image.path, 7).as_ref(), Some(&path));
        assert_eq!(jdk_has_class_at(&image, &[], 8, "p.One"), Some(true));
        assert_eq!(FALLBACK_HASH_LOOKUPS.get(), 2);
        let modified = path.metadata().unwrap().modified().unwrap();
        let size = path.metadata().unwrap().len();
        write("Two");
        assert_eq!(path.metadata().unwrap().len(), size);
        File::options()
            .write(true)
            .open(&path)
            .unwrap()
            .set_modified(modified + std::time::Duration::from_secs(10))
            .unwrap();
        assert_eq!(jdk_has_class_at(&image, &[], 8, "p.Two"), Some(true));
        assert_eq!(FALLBACK_HASH_LOOKUPS.get(), 3);
        // Equal size and restored mtime: only the change time moves, within
        // one clock tick of the previous write.
        write("Six");
        File::options()
            .write(true)
            .open(&path)
            .unwrap()
            .set_modified(modified + std::time::Duration::from_secs(10))
            .unwrap();
        assert_eq!(path.metadata().unwrap().len(), size);
        assert_eq!(jdk_has_class_at(&image, &[], 8, "p.Two"), Some(false));
        assert_eq!(jdk_has_class_at(&image, &[], 8, "p.Six"), Some(true));
        write("Replacement");
        File::options()
            .write(true)
            .open(&path)
            .unwrap()
            .set_modified(modified + std::time::Duration::from_secs(10))
            .unwrap();
        assert_eq!(jdk_has_class_at(&image, &[], 8, "p.One"), Some(false));
        assert_eq!(
            jdk_has_class_at(&image, &[], 8, "p.Replacement"),
            Some(true)
        );
    }

    /// REQ-3108, REQ-3114: an archive replaced between the scan that hashed
    /// it and the first lookup serves its current classes, and that index is
    /// neither cached nor memoized under the earlier digest.
    #[test]
    fn an_archive_replaced_after_its_scan_is_not_filed_under_the_old_hash() {
        let _lease = crate::open_stub_cache();
        let tmp = TempDir::new().unwrap();
        let path = tmp.path().join("lib.jar");
        let jar = |class: &str| {
            let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
            zip.start_file(class, zip::write::SimpleFileOptions::default())
                .unwrap();
            zip.write_all(b"\xCA\xFE\xBA\xBE\x00\x00\x00\x34").unwrap();
            // A previous run can hold a valid index of the scanned archive.
            // Give this run its own content so it exercises a cold build.
            zip.write_all(tmp.path().as_os_str().as_encoded_bytes())
                .unwrap();
            zip.finish().unwrap().into_inner()
        };
        let scanned = jar("a/Scanned.class");
        let hash = *vlie_common::ContentHash::of_archive_bytes(&scanned).as_bytes();
        std::fs::write(&path, jar("a/Replaced.class")).unwrap();

        let index = cached_jar_class_index(&path, hash, None);
        assert!(index.contains("a.Replaced") && !index.contains("a.Scanned"));
        crate::drain_stub_cache();
        assert!(disk_cache::read_archive_index(&hash, None).is_none());

        // The scanned bytes return: the old digest now indexes them.
        std::fs::write(&path, &scanned).unwrap();
        let index = cached_jar_class_index(&path, hash, None);
        assert!(index.contains("a.Scanned") && !index.contains("a.Replaced"));
    }

    /// A jar with `entries` unique to this run, so no cache an earlier run
    /// filled answers for it, written to `dir`; its content hash comes back.
    fn unique_jar(dir: &Path, entries: &[&str]) -> (PathBuf, [u8; 16]) {
        let path = dir.join("lib.jar");
        let mut zip = zip::ZipWriter::new(std::fs::File::create(&path).unwrap());
        let options = zip::write::SimpleFileOptions::default();
        for entry in entries {
            zip.start_file(*entry, options).unwrap();
            zip.write_all(b"class").unwrap();
        }
        zip.start_file("META-INF/unique", options).unwrap();
        zip.write_all(dir.as_os_str().as_encoded_bytes()).unwrap();
        zip.finish().unwrap();
        let hash = *vlie_common::ContentHash::of_archive(&path)
            .unwrap()
            .as_bytes();
        (path, hash)
    }

    /// REQ-7432: an archive that read without a nameable class, a jar with
    /// a manifest alone or with the JDK's internal packages alone, is stored
    /// as the empty index it is, so a restart builds nothing for it.
    #[test]
    fn an_archive_without_nameable_classes_is_stored_empty() {
        let _lease = crate::open_stub_cache();
        let db = VlieDatabase::new();
        for entries in [&[][..], &["sun/internal/Hidden.class"][..]] {
            let tmp = TempDir::new().unwrap();
            let (path, hash) = unique_jar(tmp.path(), entries);
            let entry = JarEntry::new(path, hash);
            assert!(disk_cache::read_archive_index(&hash, None).is_none());
            assert!(jar_symbol_index(&db, entry.jar_id(&db)).is_empty());
            crate::drain_stub_cache();
            assert!(disk_cache::read_archive_index(&hash, None).is_some());
            let stored = crate::symbol_cache::read_archive_symbols(&hash, None, None);
            assert!(stored.is_some_and(|index| index.is_empty()));
        }
    }

    /// REQ-8624, REQ-7432: a symbol index build parses each class source can
    /// name that no lookup parsed before, and stores the index alone. A
    /// lookup then stores the stub the build left in the memo, and does not
    /// parse its class again.
    #[test]
    fn a_symbol_index_build_stores_no_stub_until_a_lookup_asks_for_it() {
        let _lease = crate::open_stub_cache();
        let tmp = TempDir::new().unwrap();
        // The last one is an anonymous class, which the build passes over.
        let names = ["bulk/Early", "bulk/Later", "bulk/Never", "bulk/Never$1"];
        let classes = names.map(minimal_class);
        let paths = names.map(|name| format!("{name}.class"));
        let entries: Vec<_> = paths
            .iter()
            .zip(&classes)
            .map(|(path, class)| (path.as_str(), class.as_slice()))
            .collect();
        let (path, hash) = jar_of_classes(tmp.path(), &entries);
        let cache_dir = disk_cache::default_cache_dir(None);
        let stored = || {
            crate::drain_stub_cache();
            paths.each_ref().map(|path| {
                disk_cache::read_class_stub_from_cache(hash, path, &cache_dir)
                    .unwrap()
                    .is_some()
            })
        };
        let db = VlieDatabase::new();
        let jar = JarEntry::new(path, hash).jar_id(&db);
        let look_up = |path: &str| {
            lookup_class_stub(&db, jar, InternedPath::new(&db, SmolStr::from(path)))
                .expect("the class parses")
        };
        let parses = || {
            classes
                .each_ref()
                .map(|class| crate::class_parser::parse_counts::of(class))
        };

        look_up(&paths[0]);
        assert_eq!(parses(), [1, 0, 0, 0]);
        assert_eq!(stored(), [true, false, false, false]);
        assert_eq!(jar_symbol_index(&db, jar).entries().len(), 3);
        assert_eq!(parses(), [1, 1, 1, 0]);
        assert_eq!(stored(), [true, false, false, false]);
        assert!(crate::symbol_cache::read_archive_symbols(&hash, None, None).is_some());
        let built = stub_memo().get(hash, &paths[1]).unwrap();
        assert!(!built.stored);
        assert!(Arc::ptr_eq(&look_up(&paths[1]), &built.stub));
        assert_eq!(parses(), [1, 1, 1, 0]);
        assert_eq!(stored(), [true, true, false, false]);
    }

    /// A class that cannot be read is not a class without members: the index
    /// built around it is served but neither stored nor kept in the memo, so
    /// the next lookup builds again.
    #[test]
    fn an_index_built_around_an_unreadable_class_is_not_stored() {
        let _lease = crate::open_stub_cache();
        let tmp = TempDir::new().unwrap();
        let (path, hash) = unique_jar(tmp.path(), &["p/Gone.class"]);
        let classes = JarClassIndex::build_from_path(&path, None).unwrap();
        std::fs::remove_file(&path).unwrap();
        let index = cached_jar_symbol_index(&path, hash, None, None, &classes, &|| {});
        assert_eq!(
            index
                .entries()
                .iter()
                .map(|e| e.qualified_name())
                .collect::<Vec<_>>(),
            ["p.Gone"]
        );
        crate::drain_stub_cache();
        assert!(crate::symbol_cache::read_archive_symbols(&hash, None, None).is_none());
        // The memo gave the slot up, so a rebuilt archive is read afresh.
        let restored = tmp.path().join("restored");
        std::fs::create_dir(&restored).unwrap();
        let (restored_path, _) = unique_jar(&restored, &["p/Gone.class"]);
        let again = cached_jar_symbol_index(&restored_path, hash, None, None, &classes, &|| {});
        assert!(!std::sync::Arc::ptr_eq(&index, &again));
    }

    /// A cancelled revision stops a cold build between classes.
    #[test]
    fn a_cold_symbol_build_checks_for_cancellation_between_classes() {
        let tmp = TempDir::new().unwrap();
        let (path, hash) = unique_jar(tmp.path(), &["p/A.class", "p/B.class"]);
        let classes = JarClassIndex::build_from_path(&path, None).unwrap();
        let outcome = std::panic::catch_unwind(|| {
            cached_jar_symbol_index(&path, hash, None, None, &classes, &|| panic!("cancelled"))
        });
        assert!(outcome.is_err());
    }

    /// Serializes unit tests that deliberately hold the store's write lock
    /// for several seconds when run inside a single test process.
    static WRITE_LOCK_TEST_MUTEX: parking_lot::Mutex<()> = parking_lot::Mutex::new(());

    /// REQ-3114: a cold index lookup builds the index without waiting for
    /// the store's writer, which another thread or process can hold for as
    /// long as it likes; the index reaches the store once the writer frees.
    #[test]
    fn a_cold_index_lookup_waits_for_no_writer() {
        let _guard = WRITE_LOCK_TEST_MUTEX.lock();
        let _lease = crate::open_stub_cache();
        let tmp = TempDir::new().unwrap();
        let path = tmp.path().join("lib.jar");
        let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
        // A class name no other run filed, so the lookup misses the store.
        let class = format!("contended/C{}.class", std::process::id());
        zip.start_file(class.as_str(), zip::write::SimpleFileOptions::default())
            .unwrap();
        zip.write_all(tmp.path().as_os_str().as_encoded_bytes())
            .unwrap();
        let bytes = zip.finish().unwrap().into_inner();
        std::fs::write(&path, &bytes).unwrap();
        let hash = *vlie_common::ContentHash::of_archive_bytes(&bytes).as_bytes();
        assert!(disk_cache::read_archive_index(&hash, None).is_none());

        let store = vlie_store::Store::shared(&disk_cache::default_cache_dir(None)).unwrap();
        let (held, holding) = std::sync::mpsc::channel();
        let (release, released) = std::sync::mpsc::channel::<()>();
        let hold = std::time::Duration::from_secs(10);
        let holder = std::thread::spawn(move || {
            store.write(|_| {
                held.send(()).unwrap();
                let _ = released.recv_timeout(hold);
                Ok(())
            })
        });
        holding.recv().unwrap();
        let started = std::time::Instant::now();
        let index = cached_jar_class_index(&path, hash, None);
        let waited = started.elapsed();
        release.send(()).unwrap();
        holder.join().unwrap().unwrap();
        assert!(index.contains(&format!("contended.C{}", std::process::id())));
        assert!(waited < hold, "the lookup waited {waited:?} for the writer");
        crate::drain_stub_cache();
        assert!(disk_cache::read_archive_index(&hash, None).is_some());
    }

    /// REQ-1155, REQ-3108: retiring an archive with no publisher active and
    /// pruning its marker still prevents a stale `JarId` from storing replaced
    /// bytes under the old hash, because the queued write carries the archive's
    /// location identity and commit checks `archive:<location>`.
    #[test]
    fn stale_jar_id_lookup_after_retirement_and_pruning_stores_nothing_under_old_hash() {
        let _guard = WRITE_LOCK_TEST_MUTEX.lock();
        let lease = crate::open_stub_cache().expect("shared stub cache opens");
        let cache_dir = shared_cache_dir();
        let tmp = TempDir::new().unwrap();
        let (jar_path, old_hash) = jar_of_classes(
            tmp.path(),
            &[("stale/Target.class", &minimal_class("stale/Target"))],
        );
        let old_entry = JarEntry::new(jar_path.clone(), old_hash);
        disk_cache::record_archives(&cache_dir, std::slice::from_ref(&old_entry)).unwrap();

        // Replace the archive on disk at the exact same path with different bytes
        // and retire `old_hash` with no publisher active, then prune the marker.
        let replacement_bytes = minimal_class("stale/Target");
        {
            let mut zip = zip::ZipWriter::new(std::fs::File::create(&jar_path).unwrap());
            let opts = zip::write::SimpleFileOptions::default();
            zip.start_file("stale/Target.class", opts).unwrap();
            std::io::Write::write_all(&mut zip, &replacement_bytes).unwrap();
            zip.start_file("stale/Extra.class", opts).unwrap();
            std::io::Write::write_all(&mut zip, &minimal_class("stale/Extra")).unwrap();
            zip.finish().unwrap();
        }
        let new_hash = *vlie_common::ContentHash::of_classpath_entry(&jar_path)
            .unwrap()
            .as_bytes();
        assert_ne!(new_hash, old_hash);
        disk_cache::record_archives(&cache_dir, &[JarEntry::new(jar_path, new_hash)]).unwrap();
        // Prune the marker in a subsequent write transaction with no publisher active.
        assert!(lease.store().prune_retired_archives().unwrap() >= 1);
        assert!(
            !lease
                .store()
                .write(|w| w.archive_retired(&old_hash))
                .unwrap(),
            "retirement marker must be pruned before stale JarId lookup"
        );

        // An older database snapshot still holding `JarId(jar_path, old_hash)`
        // runs `lookup_class_stub`; nothing may be stored under `old_hash`.
        let db = VlieDatabase::new();
        let stale_jar = old_entry.jar_id(&db);
        let class_path = InternedPath::new(&db, SmolStr::from("stale/Target.class"));
        let _ = lookup_class_stub(&db, stale_jar, class_path);
        crate::drain_stub_cache();

        assert!(
            disk_cache::read_class_stub_from_cache(old_hash, "stale/Target.class", &cache_dir)
                .unwrap()
                .is_none(),
            "stale JarId lookup must never persist replaced bytes under the retired hash"
        );
    }

    /// REQ-3114: while another writer holds the store, `jar_class_index` and
    /// `lookup_class_stub` build and return their results without waiting
    /// for it and leave the store untouched, so neither query writes the
    /// disk cache. Both results reach the store only through the cache
    /// writer, once the store frees and the writer flushes.
    #[test]
    fn the_stub_queries_write_no_disk_cache_inside_a_query() {
        let _guard = WRITE_LOCK_TEST_MUTEX.lock();
        let _lease = crate::open_stub_cache();
        let tmp = TempDir::new().unwrap();
        let (path, hash) = jar_of_classes(
            tmp.path(),
            &[("pure/Plain.class", &minimal_class("pure/Plain"))],
        );
        let cache_dir = disk_cache::default_cache_dir(None);
        assert!(disk_cache::read_archive_index(&hash, None).is_none());
        assert!(
            disk_cache::read_class_stub_from_cache(hash, "pure/Plain.class", &cache_dir)
                .unwrap()
                .is_none()
        );

        let store = vlie_store::Store::shared(&cache_dir).unwrap();
        let (held, holding) = std::sync::mpsc::channel();
        let (release, released) = std::sync::mpsc::channel::<()>();
        let hold = std::time::Duration::from_secs(10);
        let holder = std::thread::spawn(move || {
            store.write(|_| {
                held.send(()).unwrap();
                let _ = released.recv_timeout(hold);
                Ok(())
            })
        });
        holding.recv().unwrap();

        let db = VlieDatabase::new();
        let jar = JarEntry::new(path, hash).jar_id(&db);
        let started = std::time::Instant::now();
        let index = jar_class_index(&db, jar);
        let stub = lookup_class_stub(
            &db,
            jar,
            InternedPath::new(&db, SmolStr::from("pure/Plain.class")),
        );
        let waited = started.elapsed();
        let on_disk = (
            disk_cache::read_archive_index(&hash, None).is_some(),
            disk_cache::read_class_stub_from_cache(hash, "pure/Plain.class", &cache_dir)
                .unwrap()
                .is_some(),
        );
        // A query that wrote would have timed out the holder, whose receiver
        // is gone: the assertions below then name the failure.
        let _ = release.send(());
        holder.join().unwrap().unwrap();

        assert!(index.contains("pure.Plain"));
        assert!(stub.is_some_and(|stub| stub.fqn.ends_with("Plain")));
        assert!(waited < hold, "a query waited {waited:?} for the writer");
        assert_eq!(on_disk, (false, false), "a query wrote the disk cache");

        // Waits without a deadline: the store is shared with every test process.
        crate::cache_writer::flush(None);
        assert!(disk_cache::read_archive_index(&hash, None).is_some());
        assert!(
            disk_cache::read_class_stub_from_cache(hash, "pure/Plain.class", &cache_dir)
                .unwrap()
                .is_some()
        );
    }

    fn make_test_jar() -> Vec<u8> {
        let buf = Cursor::new(Vec::new());
        let mut zip = zip::ZipWriter::new(buf);
        let options = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Stored);

        // Add a minimal class file (just the magic number and version)
        let class_bytes = b"\xCA\xFE\xBA\xBE\x00\x00\x00\x34";
        zip.start_file("Test.class", options).unwrap();
        zip.write_all(class_bytes).unwrap();

        zip.finish().unwrap().into_inner()
    }

    #[test]
    fn class_stub_cache_miss_reads_from_jar() {
        let db = VlieDatabase::new();
        let jar_bytes = make_test_jar();
        let tmp = TempDir::new().unwrap();
        let jar_path = tmp.path().join("test.jar");
        std::fs::write(&jar_path, &jar_bytes).unwrap();

        let jar = JarEntry::new(
            jar_path,
            *vlie_common::ContentHash::of_archive_bytes(&jar_bytes).as_bytes(),
        )
        .jar_id(&db);
        let class_path = InternedPath::new(&db, SmolStr::from("Test.class"));

        let result = lookup_class_stub(&db, jar, class_path)
            .expect("an incomplete class file has a named unreadable stub");
        assert_eq!(result.fqn, "Test");
        assert!(result.parse_failed());
        assert!(
            result
                .rejected_at(&vlie_common::TargetVersions::default())
                .is_some()
        );
    }

    #[test]
    fn jar_class_index_builds_from_jar() {
        let db = VlieDatabase::new();
        let jar_bytes = make_test_jar();
        let tmp = TempDir::new().unwrap();
        let jar_path = tmp.path().join("test.jar");
        std::fs::write(&jar_path, &jar_bytes).unwrap();

        let jar = JarEntry::new(
            jar_path,
            *vlie_common::ContentHash::of_archive_bytes(&jar_bytes).as_bytes(),
        )
        .jar_id(&db);

        let index = jar_class_index(&db, jar);
        assert!(!index.is_empty());
        assert!(index.contains("Test"));
    }

    /// Concurrent misses for one archive must build it once and share the
    /// result. Before the memo handed out an `Arc<OnceLock>` slot, the build ran
    /// *outside* the map lock, so N simultaneous misses each indexed the same
    /// archive independently — N times the CPU and transient memory for the
    /// ~30k-class JDK image, and N racing writers of the same on-disk index.
    ///
    /// `Arc::ptr_eq` across every thread is the observable form of "built once":
    /// each independent build would have produced its own allocation.
    #[test]
    fn concurrent_index_misses_build_once() {
        let tmp = TempDir::new().unwrap();
        let jar_path = tmp.path().join("single-flight.jar");
        std::fs::write(&jar_path, make_test_jar()).unwrap();

        const THREADS: usize = 8;
        let barrier = std::sync::Arc::new(std::sync::Barrier::new(THREADS));
        let indexes: Vec<Arc<JarClassIndex>> = std::thread::scope(|scope| {
            let handles: Vec<_> = (0..THREADS)
                .map(|_| {
                    let barrier = barrier.clone();
                    let path = jar_path.clone();
                    scope.spawn(move || {
                        // Release every thread into the miss at once, so the old
                        // build-outside-the-lock path really does race.
                        barrier.wait();
                        index_from_path(&path, None)
                    })
                })
                .collect();
            handles.into_iter().map(|h| h.join().unwrap()).collect()
        });

        let first = &indexes[0];
        for (i, idx) in indexes.iter().enumerate() {
            assert!(
                Arc::ptr_eq(first, idx),
                "thread {i} got a separately built index — the build is not single-flight"
            );
        }
        // Guard against the assertion above passing on a shared *empty* index.
        assert!(first.contains("Test"));
    }

    /// REQ-3120: warming and demand share one slot per archive, whichever
    /// reaches it first, and a release-specific view keeps a slot of its own.
    #[test]
    fn warming_and_demand_share_one_index_per_archive_and_release() {
        let tmp = TempDir::new().unwrap();
        let jar_bytes = make_test_jar();
        let jar_path = tmp.path().join("prefetch-race.jar");
        std::fs::write(&jar_path, &jar_bytes).unwrap();
        let hash = *vlie_common::ContentHash::of_archive_bytes(&jar_bytes).as_bytes();
        let entry = JarEntry::new(jar_path.clone(), hash);
        let released = JarEntry::at_release(jar_path, hash, 8);

        let db = VlieDatabase::new();
        let barrier = std::sync::Barrier::new(2);
        let (warmed, demanded) = std::thread::scope(|scope| {
            let warm = scope.spawn(|| {
                barrier.wait();
                warm_archive_index(&entry.path, entry.hash, entry.release)
            });
            barrier.wait();
            let demanded = jar_class_index(&db, entry.jar_id(&db));
            (warm.join().unwrap(), demanded)
        });
        assert!(Arc::ptr_eq(&warmed, &demanded), "one build serves both");
        assert!(demanded.contains("Test"));

        let warmed_release = warm_archive_index(&released.path, released.hash, released.release);
        let demanded_release = jar_class_index(&db, released.jar_id(&db));
        assert!(Arc::ptr_eq(&warmed_release, &demanded_release));
        assert!(
            !Arc::ptr_eq(&warmed, &warmed_release),
            "a release view is a separate slot"
        );
    }

    /// REQ-3120: a cancelled prefetch leaves demand lookups building on
    /// their own, and the results match a joined one's.
    #[test]
    fn a_cancelled_prefetch_leaves_demand_lookups_authoritative() {
        let tmp = TempDir::new().unwrap();
        let archives: Vec<JarEntry> = (0..3)
            .map(|i| {
                let path = tmp.path().join(format!("cancelled-{i}.jar"));
                std::fs::write(&path, make_test_jar()).unwrap();
                JarEntry::new(path, [0; 16])
            })
            .collect();
        let prefetch = crate::prefetch_archives(archives.clone(), 4);
        prefetch.cancel();
        prefetch.join();

        let db = VlieDatabase::new();
        for archive in &archives {
            assert!(jar_class_index(&db, archive.jar_id(&db)).contains("Test"));
        }
    }

    /// REQ-3117: a build that unwinds leaves its key's slot empty and the map
    /// lock usable, so the next caller builds again and every later caller
    /// shares that build.
    #[test]
    fn an_unwound_build_is_retried_by_the_next_caller() {
        let memo = ArchiveMemo::new(2);
        let unwound = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            memo.get_or_init(7, || -> Arc<u32> { panic!("the index build failed") })
        }));
        assert!(unwound.is_err());

        let built = memo.get_or_init(7, || Arc::new(1));
        assert_eq!(*built, 1);
        let shared = memo.get_or_init(7, || -> Arc<u32> {
            panic!("a built slot must not build again")
        });
        assert!(Arc::ptr_eq(&built, &shared));
    }

    #[test]
    fn is_jimage_path_detects_modules() {
        assert!(is_jimage_path(Path::new("/usr/lib/jvm/java/lib/modules")));
        assert!(!is_jimage_path(Path::new(
            "/usr/lib/jvm/java/jre/lib/rt.jar"
        )));
    }

    #[test]
    fn archive_entry_binary_names_preserve_class_identity() {
        for (archive, entry, name) in [
            ("lib.jar", "pkg/Broken.class", "pkg.Broken"),
            ("lib.jar", "Broken.class", "Broken"),
            ("lib.jar", "pkg/Outer$Broken.class", "pkg.Outer$Broken"),
            (
                "lib.jar",
                "META-INF/versions/17/pkg/Broken.class",
                "pkg.Broken",
            ),
            (
                "lib/modules",
                "/java.base/java/lang/Broken.class",
                "java.lang.Broken",
            ),
            (
                "lib/ct.sym",
                "89/java.base/java/lang/Broken.sig",
                "java.lang.Broken",
            ),
            (
                "lib/ct.sym",
                "8/java/lang/Outer$Broken.sig",
                "java.lang.Outer$Broken",
            ),
            ("classes/modules", "pkg/Broken.class", "pkg.Broken"),
            ("classes/ct.sym", "pkg/Broken.class", "pkg.Broken"),
        ] {
            assert_eq!(archive_entry_binary_name(Path::new(archive), entry), name);
        }
    }

    /// Verifies that changing `ClasspathInput` (via Salsa setter) triggers
    /// A jar containing one class named `fqn`, so two jars can be given the
    /// same class name to exercise classpath shadowing.
    fn make_jar_with(fqn: &str) -> Vec<u8> {
        let buf = Cursor::new(Vec::new());
        let mut zip = zip::ZipWriter::new(buf);
        let options = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Stored);
        zip.start_file(format!("{}.class", fqn.replace('.', "/")), options)
            .unwrap();
        zip.write_all(b"\xCA\xFE\xBA\xBE\x00\x00\x00\x34").unwrap();
        zip.finish().unwrap().into_inner()
    }

    /// A jar containing one class per name in `fqns`, for tests that need
    /// several classes indexed together (e.g. checking a package-level
    /// scan sees only the direct ones).
    fn make_jar_with_many(fqns: &[&str]) -> Vec<u8> {
        let buf = Cursor::new(Vec::new());
        let mut zip = zip::ZipWriter::new(buf);
        let options = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Stored);
        for fqn in fqns {
            zip.start_file(format!("{}.class", fqn.replace('.', "/")), options)
                .unwrap();
            zip.write_all(b"\xCA\xFE\xBA\xBE\x00\x00\x00\x34").unwrap();
        }
        zip.finish().unwrap().into_inner()
    }

    fn classpath_of(db: &VlieDatabase, jars: &[std::path::PathBuf]) -> ClasspathInput {
        let entries: Vec<JarEntry> = jars
            .iter()
            .map(|p| {
                JarEntry::new(
                    p.clone(),
                    *vlie_common::ContentHash::of_archive(p).unwrap().as_bytes(),
                )
            })
            .collect();
        ClasspathInput::new(db, Arc::from(entries.as_slice()))
    }

    /// The merged map answers with the *first* archive that carries a class,
    /// which is what the JVM does: an earlier classpath entry shadows a
    /// same-named class in a later one. The per-archive scan this replaced got
    /// that from iteration order; the merged map has to get it from insertion
    /// order, so it is worth pinning.
    #[test]
    fn merged_index_resolves_to_the_first_archive_that_has_the_class() {
        let db = VlieDatabase::new();
        let tmp = TempDir::new().unwrap();
        let first = tmp.path().join("first.jar");
        let second = tmp.path().join("second.jar");
        std::fs::write(&first, make_jar_with("com.example.Dup")).unwrap();
        std::fs::write(&second, make_jar_with("com.example.Dup")).unwrap();

        let classpath = classpath_of(&db, &[first, second]);
        let index = classpath_class_index(&db, classpath);

        let location = index
            .location("com.example.Dup")
            .expect("the class is on the classpath");
        assert_eq!(location.jar_index, 0, "the earlier jar must win");
        assert_eq!(location.class_path, "com/example/Dup.class");
    }

    /// Absence from the merged map is a complete answer — the negative caching
    /// the per-archive scan could not provide, since it had to consult every
    /// archive before concluding "no".
    #[test]
    fn relocated_facade_is_imported_from_its_kotlin_package() {
        let db = VlieDatabase::new();
        let tmp = TempDir::new().unwrap();
        let jar = tmp.path().join("relocated.jar");
        let mut zip = zip::ZipWriter::new(std::fs::File::create(&jar).unwrap());
        let options = zip::write::SimpleFileOptions::default();
        zip.start_file("jvm/Top.class", options).unwrap();
        zip.start_file("META-INF/test.kotlin_module", options)
            .unwrap();
        for word in [3u32, 2, 4, 0, 0] {
            zip.write_all(&word.to_be_bytes()).unwrap();
        }
        // Package "src", JVM short name "Top", JVM package table index 0.
        zip.write_all(b"\x0a\x0c\x0a\x03src\x2a\x03Top\x30\x00\x1a\x03jvm")
            .unwrap();
        zip.finish().unwrap();
        let index = classpath_class_index(&db, classpath_of(&db, &[jar]));
        assert_eq!(index.kotlin_facade_candidates("src"), ["jvm.Top"]);
        assert!(index.kotlin_facade_candidates("jvm").is_empty());
        assert!(index.may_have_kotlin_facades("src"));
        assert!(!index.may_have_kotlin_facades("jvm"));
    }

    #[test]
    fn merged_index_reports_absent_classes_and_packages() {
        let db = VlieDatabase::new();
        let tmp = TempDir::new().unwrap();
        let jar = tmp.path().join("lib.jar");
        std::fs::write(&jar, make_jar_with("com.example.deep.Thing")).unwrap();

        let index = classpath_class_index(&db, classpath_of(&db, &[jar]));
        assert!(index.kotlin_facades.is_empty());
        assert_eq!(
            index.kotlin_facade_candidates("com.example.deep"),
            ["com.example.deep.Thing"]
        );
        assert!(index.may_have_kotlin_facades("com.example.deep"));
        assert!(!index.may_have_kotlin_facades("com.example"));
        assert!(!index.may_have_kotlin_facades("org.other"));

        assert!(index.location("com.example.deep.Nope").is_none());
        assert!(index.location("org.other.Thing").is_none());
        // A class in `com.example.deep` makes every ancestor package exist,
        // because `has_package` asks about the package *or any subpackage*.
        assert!(index.has_package("com.example.deep"));
        assert!(index.has_package("com.example"));
        assert!(index.has_package("com"));
        assert!(!index.has_package("com.example.shallow"));
        assert!(!index.has_package("org"));
        // The empty package asks whether the classpath indexed anything at all.
        assert!(index.has_package(""));
        assert!(!MergedClassIndex::default().has_package(""));
    }

    #[test]
    fn facade_fallback_uses_qualified_names_indexed_by_package() {
        let mut index = MergedClassIndex::default();
        index.unmapped_jars.insert(1);
        index.insert("p.Shadowed", 0, "p/Shadowed.class");
        index.insert("p.Shadowed", 1, "p/Shadowed.class");
        index.insert("p.Facade", 1, "p/Facade.class");
        index.insert("p.child.Nested", 1, "p/child/Nested.class");
        index.insert("other.Unrelated", 1, "other/Unrelated.class");
        index.insert("DefaultFacade", 1, "DefaultFacade.class");

        assert_eq!(
            index.by_package["p"],
            ["p.Shadowed", "p.Facade"],
            "facade lookup needs the qualified keys for just this package's classes"
        );
        assert_eq!(index.kotlin_facade_candidates("p"), ["p.Facade"]);
        assert_eq!(index.kotlin_facade_candidates(""), ["DefaultFacade"]);
        assert!(index.kotlin_facade_candidates("absent").is_empty());
    }

    /// `classes_in_package` is the candidate-scan `classpath_package_member`
    /// (in `vlie-def`) needs to find a Kotlin top-level function's
    /// synthetic file-facade class — Kotlin source never names it, so it
    /// can't be found by exact-name lookup the way an ordinary type is.
    /// Must return only *direct* children of the package (never a
    /// subpackage's class, and never a class from an unrelated package that
    /// merely shares a prefix).
    #[test]
    fn classes_in_package_lists_only_direct_children() {
        let db = VlieDatabase::new();
        let tmp = TempDir::new().unwrap();
        let jar = tmp.path().join("lib.jar");
        std::fs::write(
            &jar,
            make_jar_with_many(&[
                "kotlinx.coroutines.BuildersKt",
                "kotlinx.coroutines.channels.ChannelsKt",
                "kotlinx.coroutinesx.Unrelated",
            ]),
        )
        .unwrap();

        let index = classpath_class_index(&db, classpath_of(&db, &[jar]));
        let mut direct = index.classes_in_package("kotlinx.coroutines");
        direct.sort_unstable();

        assert_eq!(direct, vec!["BuildersKt"]);
    }

    /// REQ-8541, issue #508: `classpath_package_member` takes the first match
    /// from `classes_in_package`, so the list must come back in the same
    /// order on every run, whatever order the archive's index iterates in.
    #[test]
    fn classes_in_package_returns_names_sorted() {
        let db = VlieDatabase::new();
        let tmp = TempDir::new().unwrap();
        let jar = tmp.path().join("lib.jar");
        let names: Vec<String> = (0..12).map(|i| format!("Facade{i:02}Kt")).collect();
        let fqns: Vec<String> = names.iter().rev().map(|n| format!("p.{n}")).collect();
        let fqn_refs: Vec<&str> = fqns.iter().map(String::as_str).collect();
        std::fs::write(&jar, make_jar_with_many(&fqn_refs)).unwrap();

        let index = classpath_class_index(&db, classpath_of(&db, &[jar]));

        assert_eq!(index.classes_in_package("p"), names);
    }

    /// The merged map is derived per classpath, so changing the classpath must
    /// rebuild it. A batch run never mutates an input, so this is invisible to
    /// every benchmark and only surfaces in the LSP as a wrong answer.
    #[test]
    fn classpath_change_invalidates_the_merged_index() {
        let mut db = VlieDatabase::new();
        let tmp = TempDir::new().unwrap();
        let first = tmp.path().join("first.jar");
        let second = tmp.path().join("second.jar");
        std::fs::write(&first, make_jar_with("com.example.Only")).unwrap();
        std::fs::write(&second, make_jar_with("com.example.Added")).unwrap();

        let classpath = classpath_of(&db, std::slice::from_ref(&first));
        db.set_classpath(classpath);
        let before = classpath_class_index(&db, classpath);
        assert!(before.location("com.example.Added").is_none());
        assert_eq!(
            before.kotlin_facade_candidates("com.example"),
            ["com.example.Only"]
        );

        let entries = vec![
            JarEntry::new(
                first.clone(),
                *vlie_common::ContentHash::of_archive(&first)
                    .unwrap()
                    .as_bytes(),
            ),
            JarEntry::new(
                second.clone(),
                *vlie_common::ContentHash::of_archive(&second)
                    .unwrap()
                    .as_bytes(),
            ),
        ];
        use salsa::Setter;
        classpath
            .set_jars(&mut db)
            .to(Arc::from(entries.as_slice()));

        let after = classpath_class_index(&db, classpath);
        assert!(
            after.location("com.example.Added").is_some(),
            "the merged index served a stale answer after the classpath changed"
        );
        assert!(after.location("com.example.Only").is_some());

        let fresh = VlieDatabase::new();
        let fresh_classpath = classpath_of(&fresh, &[first, second]);
        let fresh_index = classpath_class_index(&fresh, fresh_classpath);
        assert_eq!(
            after.kotlin_facade_candidates("com.example"),
            fresh_index.kotlin_facade_candidates("com.example")
        );
    }

    /// re-computation of `classpath_jar_indexes`.
    #[test]
    fn classpath_change_invalidates_jar_indexes() {
        let mut db = VlieDatabase::new();
        let tmp = TempDir::new().unwrap();
        let jar_path = tmp.path().join("lib.jar");
        let jar_bytes = make_test_jar();
        std::fs::write(&jar_path, &jar_bytes).unwrap();

        let entry = JarEntry::new(
            jar_path,
            *vlie_common::ContentHash::of_archive_bytes(&jar_bytes).as_bytes(),
        );
        let jars1: Arc<[JarEntry]> = Arc::from(vec![entry].as_slice());
        let classpath = ClasspathInput::new(&db, jars1);
        db.set_classpath(classpath);

        let indexes1 = classpath_jar_indexes(&db, classpath);
        assert_eq!(indexes1.len(), 1, "one jar in classpath");

        // Extend classpath with a second (non-existent) JAR.
        let extra = JarEntry::new(tmp.path().join("extra.jar"), [3u8; 16]);
        let jars2: Arc<[JarEntry]> =
            Arc::from(vec![classpath.jars(&db)[0].clone(), extra].as_slice());
        use salsa::Setter;
        classpath.set_jars(&mut db).to(jars2);

        let indexes2 = classpath_jar_indexes(&db, classpath);
        assert_eq!(
            indexes2.len(),
            2,
            "classpath change must invalidate and re-run the query"
        );
    }
}

#[cfg(test)]
mod class_directory {
    use super::*;

    /// A classpath entry may be a *directory* of `.class` files, not only a
    /// JAR — Gradle puts a version catalog's generated accessors in one with
    /// no JAR anywhere, which is how mockito's `LibrariesForLibs` import read
    /// as "not on the classpath". `a/b/C.class` indexes as the FQN `a.b.C`,
    /// exactly as the equivalent ZIP entry name would.
    #[test]
    fn a_class_directory_indexes_by_fqn() {
        let tmp = tempfile::TempDir::new().unwrap();
        let root = tmp.path();
        std::fs::create_dir_all(root.join("org/gradle/accessors/dm")).unwrap();
        std::fs::write(
            root.join("org/gradle/accessors/dm/LibrariesForLibs.class"),
            b"\xca\xfe\xba\xbe",
        )
        .unwrap();
        std::fs::write(root.join("org/gradle/accessors/dm/notes.txt"), b"ignored").unwrap();

        let (index, _) = build_directory_index(root, [0; 16]).unwrap();
        assert_eq!(
            index.class_path_for("org.gradle.accessors.dm.LibrariesForLibs"),
            Some("org/gradle/accessors/dm/LibrariesForLibs.class"),
            "a nested class file must index under its dotted FQN"
        );
        assert_eq!(index.len(), 1, "non-class files must not be indexed");
    }

    /// The directory's own mtime only moves when an entry is added or removed,
    /// so the fingerprint has to digest the tree — or a cached index survives
    /// a rebuild that changed a class in place.
    #[test]
    fn a_class_directorys_fingerprint_follows_its_contents() {
        let tmp = tempfile::TempDir::new().unwrap();
        let root = tmp.path();
        std::fs::create_dir_all(root.join("a")).unwrap();
        let class = root.join("a/B.class");
        std::fs::write(&class, b"\xca\xfe\xba\xbe").unwrap();
        let before = ContentHash::of_classpath_entry_cached(root).unwrap();

        std::fs::write(&class, b"\xca\xfe\xba\xbe\x00\x00\x00\x00").unwrap();
        assert_ne!(
            before,
            ContentHash::of_classpath_entry_cached(root).unwrap(),
            "a changed class file must change the directory's fingerprint"
        );
    }

    /// The fingerprint reports a path's kind from the metadata it reads, so a
    /// caller needs no second `stat` to tell a class directory from a JAR.
    #[test]
    fn the_fingerprint_reports_the_entry_kind() {
        let tmp = tempfile::TempDir::new().unwrap();
        let jar = tmp.path().join("a.jar");
        std::fs::write(&jar, b"PK\x05\x06").unwrap();
        assert!(!entry_fingerprint(&jar, None).1);
        assert!(entry_fingerprint(tmp.path(), None).1);
        assert!(!entry_fingerprint(&tmp.path().join("missing"), None).1);
    }

    #[test]
    fn directory_service_changes_select_a_new_jar_identity() {
        let tmp = tempfile::TempDir::new().unwrap();
        let root = tmp.path();
        std::fs::write(root.join("A.class"), b"class").unwrap();
        let db = vlie_salsa::VlieDatabase::new();
        let hash = || {
            *ContentHash::of_classpath_entry_cached(root)
                .unwrap()
                .as_bytes()
        };
        let providers = |hash| {
            let jar = vlie_salsa::JarEntry::new(root.to_owned(), hash).jar_id(&db);
            service_providers(&db, jar, "p.Svc")
        };
        let initial = hash();
        assert!(providers(initial).is_empty());
        let services = root.join("META-INF/services");
        std::fs::create_dir_all(&services).unwrap();
        let descriptor = services.join("p.Svc");
        std::fs::write(&descriptor, "p.One\n").unwrap();
        let first = hash();
        assert_ne!(initial, first);
        assert_eq!(providers(first), [SmolStr::new("p.One")]);
        let modified = descriptor.metadata().unwrap().modified().unwrap();
        std::fs::write(&descriptor, "p.Two\n").unwrap();
        File::options()
            .write(true)
            .open(&descriptor)
            .unwrap()
            .set_modified(modified)
            .unwrap();
        let second = hash();
        assert_ne!(first, second);
        assert_eq!(providers(second), [SmolStr::new("p.Two")]);
        assert_eq!(build_directory_index(root, second).unwrap().0.len(), 1);
        std::fs::remove_file(descriptor).unwrap();
        assert_eq!(initial, hash());
        assert!(providers(hash()).is_empty());
    }

    #[test]
    fn service_providers_keep_first_occurrence_order() {
        let mut services = Services::default();
        add_providers(&mut services, "p.Svc", "p.B # comment\np.A\np.B\n");
        add_providers(&mut services, "p.Svc", "p.A\np.C\n");
        assert_eq!(
            services["p.Svc"],
            [
                SmolStr::new("p.B"),
                SmolStr::new("p.A"),
                SmolStr::new("p.C")
            ]
        );
    }

    /// A class directory's services and class bytes are read although the
    /// archive reader is tried first.
    #[test]
    fn a_class_directory_is_read_after_the_archive_reader_declines_it() {
        let tmp = tempfile::TempDir::new().unwrap();
        let root = tmp.path();
        std::fs::create_dir_all(root.join("META-INF/services")).unwrap();
        std::fs::write(root.join("META-INF/services/p.Svc"), "q.Impl # c\n").unwrap();
        std::fs::write(root.join("A.class"), b"\xca\xfe").unwrap();
        assert_eq!(
            archive_service_providers(root, "p.Svc"),
            vec![SmolStr::new("q.Impl")]
        );
        assert_eq!(
            ClassReader::new(root, [0; 16]).read("A.class").unwrap(),
            b"\xca\xfe"
        );
        assert!(
            ClassReader::new(&root.join("none.jar"), [0; 16])
                .read("A.class")
                .is_err()
        );
    }

    /// REQ-3107: a directory is a class directory although its name is the
    /// one a runtime image or a `ct.sym` has, as the output of a source set
    /// named `modules` is.
    #[test]
    fn a_class_directory_named_as_a_jdk_archive_is_read_as_a_directory() {
        let tmp = tempfile::TempDir::new().unwrap();
        for (name, release) in [("modules", None), ("ct.sym", Some(17))] {
            let root = tmp.path().join(name);
            std::fs::create_dir_all(root.join("p")).unwrap();
            std::fs::write(root.join("p/A.class"), b"\xca\xfe").unwrap();
            let built = build_archive_index(&root, [0; 16], release);
            assert!(built.index.contains("p.A"), "{name}");
            assert_eq!(
                ClassReader::new(&root, [0; 16]).read("p/A.class").unwrap(),
                b"\xca\xfe",
                "{name}"
            );
        }
    }

    /// An archive index embeds the Kotlin built-ins' `ClassStub`s, so an index
    /// written by a build with an older stub format is never read back:
    /// postcard has no field names to reject it with.
    #[test]
    fn an_index_of_an_older_stub_format_misses() {
        let tmp = tempfile::TempDir::new().unwrap();
        let jar = tmp.path().join("kotlin-stdlib.jar");
        std::fs::write(&jar, b"PK\x05\x06").unwrap();
        let current = crate::disk_cache::CACHE_FORMAT_VERSION;
        assert_eq!(
            entry_fingerprint(&jar, None).0,
            archive_fingerprint_with(&jar, None, INDEX_SCHEMA_VERSION, current)
        );
        assert_ne!(
            archive_fingerprint_with(&jar, None, INDEX_SCHEMA_VERSION, current - 1),
            entry_fingerprint(&jar, None).0,
        );
    }

    /// REQ-3526, REQ-8304: an index a build of the previous schema wrote at
    /// release 8, which served `META-INF/versions/8/a/A.class`, is never read
    /// back, and the index a warm run reads equals the one a cold run builds.
    #[test]
    fn a_multi_release_index_reads_the_same_warm_and_cold() {
        use std::io::Write as _;

        let tmp = tempfile::TempDir::new().unwrap();
        let jar = tmp.path().join("versioned.jar");
        let mut zip = zip::ZipWriter::new(std::fs::File::create(&jar).unwrap());
        let options = zip::write::SimpleFileOptions::default();
        for name in [
            "META-INF/MANIFEST.MF",
            "a/A.class",
            "META-INF/versions/8/a/A.class",
            "META-INF/versions/11/a/A.class",
        ] {
            zip.start_file(name, options).unwrap();
            if name.ends_with(".MF") {
                zip.write_all(b"Manifest-Version: 1.0\r\nMulti-Release: true\r\n")
                    .unwrap();
            }
        }
        zip.finish().unwrap();

        let format = crate::disk_cache::CACHE_FORMAT_VERSION;
        let older = archive_fingerprint_with(&jar, Some(8), INDEX_SCHEMA_VERSION - 1, format);
        assert_ne!(older, entry_fingerprint(&jar, Some(8)).0);

        let cold = JarClassIndex::build_from_path(&jar, Some(8)).unwrap();
        assert_eq!(cold.class_path_for("a.A"), Some("a/A.class"));
        let hash = *vlie_common::ContentHash::of_archive(&jar)
            .unwrap()
            .as_bytes();
        let warm = warm_archive_index(&jar, hash, Some(8));
        assert!(*warm == cold);
        let persisted = crate::disk_cache::read_archive_index(&hash, Some(8));
        assert!(persisted.is_none_or(|index| index == cold));
    }

    /// BUG-1011: synthetic `.sig` entries in `ct.sym` carry the host JDK's
    /// class-file major version even for historical releases; loading one must
    /// clear `read_notes.major`/`minor` so an older toolchain JDK's
    /// `java_compiler` does not reject it as `J06009`.
    #[test]
    fn ct_sym_stubs_clear_host_class_file_version() {
        let Some(image) = crate::detect_jdk().path().map(Path::to_path_buf) else {
            vlie_common::testing::lacks("a JDK (JAVA_HOME)", false);
            return;
        };
        let Some(ct_sym) = jdk_release_view(&image, 8) else {
            vlie_common::testing::lacks("a JDK whose ct.sym serves release 8", false);
            return;
        };
        let index = index_from_path(&ct_sym, Some(8));
        let class_path = index
            .class_path_for("java.lang.String")
            .expect("release 8 ct.sym holds java.lang.String");
        let stub = load_class_stub_cached(&ct_sym.to_string_lossy(), [0u8; 16], class_path)
            .expect("parse java.lang.String from ct.sym");
        assert_eq!((stub.read_notes.major, stub.read_notes.minor), (0, 0));
        let jdk8 = vlie_common::TargetVersions {
            java: vlie_common::JavaVersion(8),
            java_compiler: vlie_common::JavaVersion(8),
            ..vlie_common::TargetVersions::default()
        };
        assert_eq!(stub.rejected_at(&jdk8), None);
    }

    #[test]
    fn release_signatures_preserve_native_handle_methods_only() {
        let Some(ct_sym) = crate::detect_jdk()
            .path()
            .and_then(|image| jdk_release_view(image, 8))
        else {
            vlie_common::testing::lacks("a JDK whose ct.sym serves release 8", false);
            return;
        };
        let index = index_from_path(&ct_sym, Some(8));
        let path = index
            .class_path_for("java.lang.invoke.MethodHandle")
            .unwrap();
        let stub = load_class_stub_cached(&ct_sym.to_string_lossy(), [0; 16], path).unwrap();
        let mut names: Vec<_> = stub
            .members
            .iter()
            .filter(|m| m.polymorphic_signature)
            .map(|m| m.name.as_str())
            .collect();
        names.sort_unstable();
        assert_eq!(names, ["invoke", "invokeExact"]);
    }
}
