// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Salsa tracked queries for bytecode stubs.
//!
//! Provides [`lookup_class_stub`], [`jar_class_index`], [`classpath_jar_indexes`]
//! and [`classpath_class_index`] queries.

use std::fs::File;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, LazyLock, OnceLock};

use rustc_hash::{FxHashMap, FxHashSet};
use smol_str::SmolStr;
use vlie_salsa::{ArchiveContent, ClasspathInput, Db, InternedPath, JarId};

use crate::disk_cache::{self, default_cache_dir};
use crate::library_callables::CallablesBuilder;
use crate::library_symbols::{LibrarySymbolIndex, library_class_name};
use crate::stub_memo::{Decoded, stub_memo};
use crate::symbol_cache::ArchiveValue;
use vlie_binary_archives::automatic_module::JarModule;
use vlie_binary_archives::jar::{
    JarClassIndex, JarReadError, JarReader, KotlinFacades, MAX_ENTRY_BYTES, read_bounded,
};
use vlie_binary_declarations::class_stub::{ClassStub, UnreadableClass};
use vlie_class_file::class_references::ClassReferences;
use vlie_core::{ContentHash, FileStamp, SERVICE_DESCRIPTOR_PREFIX, classpath_service_name};
use vlie_runtime::archive_memo::ArchiveMemo;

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
    if let Some(fqn) = path_str.strip_prefix(vlie_binary_archives::jar::BUILTINS_SENTINEL_PREFIX) {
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
    let path = Path::new(jar_path.as_str());
    load_class_stub_through(
        &mut ClassReader::with_content(path, jar_hash, db.archive_content(path)),
        jar_hash,
        path_str,
        Decoding::Lookup,
    )
    .ok()
    .flatten()
}

/// Size this crate's memo capacities for `budget`.
pub fn set_memo_capacity(db: &mut dyn Db, budget: vlie_core::MemoBudget) {
    // A stub is small and read across every file, so each worker keeps a
    // wide neighborhood of them.
    if let Some(cap) = budget.capacity(2048, 64) {
        lookup_class_stub::set_lru_capacity(db, cap);
    }
}

/// Load a `ClassStub` from the in-memory memo or shared disk cache, else read
/// and parse the archive and queue the result for the cache writer, so it
/// persists across processes.
pub fn load_class_stub_cached(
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
    if jar_hash == [0; 16] || !reader.uses_filesystem() {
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
pub fn shared_cache_dir() -> Arc<Path> {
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
pub fn path_names_class(archive: &Path, entry: &str, fqn: &str) -> bool {
    let stem = entry.rsplit_once('.').map_or(entry, |(stem, _)| stem);
    let after_first = |path| str::split_once(path, '/').map_or(path, |(_, rest)| rest);
    let name = if is_jimage_path(archive) && entry.starts_with('/') {
        // `/<module>/`
        after_first(stem.strip_prefix('/').unwrap_or(stem))
    } else if vlie_binary_archives::jar::is_ct_sym_path(archive) && entry.ends_with(".sig") {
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
pub fn archive_entry_binary_name(archive: &Path, path_str: &str) -> SmolStr {
    let class_path = path_str
        .strip_prefix("META-INF/versions/")
        .and_then(|path| path.split_once('/').map(|(_, class)| class))
        .unwrap_or(path_str);
    let class_path = if is_jimage_path(archive) && class_path.starts_with('/') {
        class_path
            .trim_start_matches('/')
            .split_once('/')
            .map_or(class_path, |(_, class)| class)
    } else if vlie_binary_archives::jar::is_ct_sym_path(archive) && class_path.ends_with(".sig") {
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
    match vlie_class_file::class_parser::parse_class_from_bytes(&bytes) {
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
            if vlie_binary_archives::jar::is_ct_sym_path(reader.path) && path_str.ends_with(".sig")
            {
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
    let path = Path::new(jar_path.as_str());
    let (index, state) = match db.archive_content(path) {
        ArchiveContent::FileSystem => {
            let built = cached_jar_class_index_state(path, jar.hash(db), jar.release(db));
            let state = if built.failure.is_some() {
                IndexState::Unreadable
            } else if built.current {
                IndexState::Current
            } else if jar.hash(db) == [0; 16] {
                IndexState::Unhashed
            } else {
                IndexState::Replaced
            };
            (built.index, state)
        }
        content => read_supplied_index(path, &content, jar.hash(db), jar.release(db)),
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

/// Index the actual bytes of an immutable supplied archive. These results
/// stay in Salsa and never populate the process or persistent disk caches.
fn read_supplied_index(
    path: &Path,
    content: &ArchiveContent,
    hash: [u8; 16],
    release: Option<u16>,
) -> (Arc<JarClassIndex>, IndexState) {
    let result = match content {
        ArchiveContent::Zip(bytes) if !is_jimage_path(path) => {
            let identity = ContentHash::of_archive_bytes(bytes);
            vlie_binary_archives::jar::open_archive_bytes(bytes)
                .and_then(|archive| match release {
                    Some(release) if vlie_binary_archives::jar::is_ct_sym_path(path) => {
                        JarClassIndex::build_from_ct_sym_archive(&archive, release)
                    }
                    _ => JarClassIndex::build_from_open_archive(path, archive, release),
                })
                .ok()
                .map(|index| (index, identity))
        }
        ArchiveContent::Directory(directory) => Some((
            directory_class_index(directory.entries().map(|(name, _)| name)),
            directory.identity(),
        )),
        _ => None,
    };
    let Some((index, actual)) = result else {
        return (Arc::default(), IndexState::Unreadable);
    };
    let state = if hash == [0; 16] {
        IndexState::Unhashed
    } else if actual.as_bytes() == &hash {
        IndexState::Current
    } else {
        IndexState::Replaced
    };
    (Arc::new(index), state)
}

/// Salsa tracked query that returns the module a classpath JAR is: an
/// explicit module with its own descriptor if genuinely modular, an automatic
/// module otherwise. See [`vlie_binary_archives::automatic_module_name`].
#[salsa::tracked(returns(clone))]
pub fn jar_module<'db>(db: &'db dyn Db, jar: JarId<'db>) -> Option<Arc<JarModule>> {
    let jar_path = jar.path(db);
    // Opens the archive and reads its manifest, so it belongs to the decode
    // budget rather than to file analysis. Missing this attributed a
    // classpath scan to whichever source file triggered it — `module-info.java`
    // read as the most expensive file in a project while containing no code.
    crate::timing::measure_decode(|| {
        let path = Path::new(jar_path.as_str());
        match db.archive_content(path) {
            ArchiveContent::FileSystem => jar_module_once(path, jar.hash(db), jar.release(db)),
            ArchiveContent::Zip(bytes) if !is_jimage_path(path) => {
                let mut archive = vlie_binary_archives::jar::open_archive_bytes(&bytes).ok()?;
                vlie_binary_archives::automatic_module::archive_module(
                    &mut archive,
                    jar.release(db),
                    Some(path),
                )
                .ok()
                .flatten()
                .map(Arc::new)
            }
            ArchiveContent::Directory(directory) => directory
                .file("module-info.class")
                .and_then(vlie_binary_archives::automatic_module::exploded_module_from_bytes)
                .map(Arc::new),
            _ => None,
        }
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
        return vlie_binary_archives::automatic_module::exploded_module(path).map(Arc::new);
    }
    if is_jimage_path(path) {
        return None;
    }
    MEMO.get_or_init_if(
        (fingerprint, hash),
        || {
            let (module, identity) =
                vlie_binary_archives::automatic_module::identified_jar_module(path, release);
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
    crate::timing::measure_decode(|| {
        let path = Path::new(jar_path.as_str());
        match db.archive_content(path) {
            ArchiveContent::FileSystem => services_once(path, jar.hash(db)),
            ArchiveContent::Zip(bytes) if !is_jimage_path(path) => Arc::new(
                vlie_binary_archives::jar::open_archive_bytes(&bytes)
                    .map(read_archive_services_from)
                    .unwrap_or_default(),
            ),
            ArchiveContent::Directory(directory) => {
                let mut services = Services::default();
                for (name, bytes) in directory.entries() {
                    if let Some(service) = classpath_service_name(name)
                        && bytes.len() <= 4 << 20
                        && let Ok(text) = std::str::from_utf8(bytes)
                    {
                        add_providers(&mut services, service, text);
                    }
                }
                Arc::new(services)
            }
            _ => Arc::default(),
        }
    })
}

/// Each service an archive declares, with the binary names of its providers.
pub type Services = FxHashMap<SmolStr, Vec<SmolStr>>;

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
            let Ok((archive, identity)) = vlie_binary_archives::jar::open_archive_identified(path)
            else {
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
    let mut services = match vlie_binary_archives::jar::open_archive(path) {
        Ok(archive) => read_archive_services_from(archive),
        Err(_) => read_directory_services(path),
    };
    services.remove(service).unwrap_or_default()
}

/// Accumulates the providers each `META-INF/services` file lists.
pub fn add_providers(services: &mut Services, service: &str, text: &str) {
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
pub fn cached_jar_class_index(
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

/// External I/O port for reading class-directory snapshots and open-archive hashes.
pub trait ClasspathIo: Send + Sync {
    /// Compute the content hash and per-file hashes of a class directory.
    fn class_directory_snapshot(
        &self,
        path: &Path,
    ) -> std::io::Result<(ContentHash, Vec<(String, ContentHash)>)>;

    /// Compute or retrieve the cached content hash of an open archive file.
    fn hash_open_archive(&self, file: &mut File) -> std::io::Result<ContentHash>;
}

/// Default OS classpath I/O implementation backed by `vlie_runtime`.
pub struct OsClasspathIo;

static OS_CLASSPATH_IO: OsClasspathIo = OsClasspathIo;

impl ClasspathIo for OsClasspathIo {
    fn class_directory_snapshot(
        &self,
        path: &Path,
    ) -> std::io::Result<(ContentHash, Vec<(String, ContentHash)>)> {
        vlie_runtime::class_directory_snapshot(path)
    }

    fn hash_open_archive(&self, file: &mut File) -> std::io::Result<ContentHash> {
        vlie_runtime::hash_open_archive_cached(file)
    }
}

/// Standalone release views lack a classpath hash. Use the same open-file
/// identity cache as classpath scans and binary readers.
fn fallback_hash(path: &Path, io: &dyn ClasspathIo) -> Option<[u8; 16]> {
    let mut file = File::open(path).ok()?;
    if !file.metadata().ok()?.is_file() {
        return None;
    }
    Some(*io.hash_open_archive(&mut file).ok()?.as_bytes())
}

fn index_from_path(path: &Path, release: Option<u16>, io: &dyn ClasspathIo) -> Arc<JarClassIndex> {
    let Some(hash) = fallback_hash(path, io) else {
        return Arc::default();
    };
    cached_jar_class_index(path, hash, release)
}

/// An archive index and whether the bytes it was built from still carry the
/// content hash it was asked for.
#[derive(Clone)]
pub struct BuiltIndex {
    pub index: Arc<JarClassIndex>,
    pub current: bool,
    /// Why the archive couldn't be read, when the index is empty for that.
    pub failure: Option<Arc<IndexFailure>>,
}

/// An archive that couldn't be read. Everyone whose classpath names it is to
/// hear of it, not only whoever read it first for all of them.
pub struct IndexFailure {
    pub reason: Arc<str>,
    pub told: vlie_runtime::context::OncePerContext,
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
            told: vlie_runtime::context::OncePerContext::default(),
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
pub fn build_archive_index(archive: &Path, hash: [u8; 16], release: Option<u16>) -> BuiltIndex {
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
        let image = vlie_binary_archives::jimage::JImage::open_for_hash(archive, hash)
            .map_err(|error| ReadError::Jdk(error.into()))?;
        let mut index = JarClassIndex::default();
        for (fqn, path) in vlie_binary_archives::jdk::jimage_entries(&image) {
            index.insert(fqn, path);
        }
        return Ok((index, Some(image.identity())));
    }
    let (opened, identity) =
        vlie_binary_archives::jar::open_archive_identified(archive).map_err(ReadError::Jar)?;
    let index = match release {
        Some(release) if vlie_binary_archives::jar::is_ct_sym_path(archive) => {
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
pub fn warm_archive_index(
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
    let content = db.archive_content(path);
    if !matches!(&content, ArchiveContent::FileSystem) {
        return build_archive_symbols_with_reader(
            path,
            [0; 16],
            jar.release(db),
            jar.source_set(db).as_ref(),
            &classes,
            &cancelled,
            ClassReader::with_content(path, jar.hash(db), content),
        )
        .index;
    }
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
    let content = db.archive_content(archive);
    if (is_jimage_path(archive) || vlie_binary_archives::jar::is_ct_sym_path(archive))
        && !match &content {
            ArchiveContent::FileSystem => archive.is_dir(),
            ArchiveContent::Directory(_) => true,
            _ => false,
        }
    {
        return false;
    }
    let (classes, state) = jar_class_index_view(db, jar);
    if state != IndexState::Current {
        return true;
    }
    match classes.kotlin_facades() {
        KotlinFacades::Present => true,
        KotlinFacades::Absent => false,
        KotlinFacades::Unknown => {
            if matches!(&content, ArchiveContent::FileSystem) {
                has_kotlin_classes(
                    archive,
                    jar.hash(db),
                    jar.release(db),
                    jar.source_set(db).as_ref(),
                    &classes,
                    &|| db.unwind_if_revision_cancelled(),
                )
            } else {
                let mut reader = ClassReader::with_content(archive, jar.hash(db), content);
                let (found, complete) = scan_kotlin_classes(&classes, &mut reader, &|| {
                    db.unwind_if_revision_cancelled();
                });
                found || !complete || !reader.current
            }
        }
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
    let (found, complete) = scan_kotlin_classes(classes, &mut reader, cancelled);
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

fn scan_kotlin_classes(
    classes: &JarClassIndex,
    reader: &mut ClassReader<'_>,
    cancelled: &dyn Fn(),
) -> (bool, bool) {
    let mut complete = true;
    for (binary, entry) in classes.iter() {
        cancelled();
        if library_class_name(binary).is_none() {
            continue;
        }
        match reader.read(entry.path()) {
            Ok(bytes) if has_kotlin_metadata(&bytes) => return (true, complete),
            Ok(_) => {}
            // Whether an unreadable class is a facade is unknown.
            Err(_) => complete = false,
        }
    }
    (false, complete)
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
pub fn cached_jar_symbol_index(
    archive: &Path,
    hash: [u8; 16],
    release: Option<u16>,
    source_set: Option<&SmolStr>,
    classes: &JarClassIndex,
    cancelled: &dyn Fn(),
) -> Arc<LibrarySymbolIndex> {
    if hash == [0; 16] {
        return build_archive_symbols(archive, hash, release, source_set, classes, cancelled).index;
    }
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
    build_archive_symbols_with_reader(
        archive,
        hash,
        release,
        source_set,
        classes,
        cancelled,
        ClassReader::new(archive, hash),
    )
}

fn build_archive_symbols_with_reader(
    archive: &Path,
    hash: [u8; 16],
    release: Option<u16>,
    source_set: Option<&SmolStr>,
    classes: &JarClassIndex,
    cancelled: &dyn Fn(),
    mut reader: ClassReader<'_>,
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
            .strip_prefix(vlie_binary_archives::jar::BUILTINS_SENTINEL_PREFIX);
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
        let mut collector = vlie_class_file::class_references::Collector::default();
        if state == IndexState::Replaced {
            collector.open();
        }
        return Arc::new(collector.finish());
    }
    let archive = Path::new(jar.path(db).as_str());
    let content = db.archive_content(archive);
    let hash = if matches!(&content, ArchiveContent::FileSystem) {
        jar.hash(db)
    } else {
        [0; 16]
    };
    let release = jar.release(db);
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
    let mut reader = ClassReader::with_content(archive, jar.hash(db), content);
    let mut collector = vlie_class_file::class_references::Collector::default();
    let mut complete = true;
    for (binary, entry) in classes.iter() {
        // The build reads every class of the archive, so it gives way to a
        // newer revision between classes.
        db.unwind_if_revision_cancelled();
        collector.declare(binary);
        if entry
            .path()
            .starts_with(vlie_binary_archives::jar::BUILTINS_SENTINEL_PREFIX)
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
pub const INDEX_SCHEMA_VERSION: u32 = 32;

/// Module and service views include the path (an automatic module can
/// derive its name from it) and the separate content identity. The same
/// metadata read also tells the caller whether to read a directory.
pub fn entry_fingerprint(archive: &Path, release: Option<u16>) -> (u64, bool) {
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
pub fn archive_fingerprint_with(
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
            .starts_with(vlie_binary_archives::jar::BUILTINS_SENTINEL_PREFIX)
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
pub struct IndexIdentity(pub Arc<JarClassIndex>);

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
pub struct ClassReader<'a> {
    path: &'a Path,
    expected: [u8; 16],
    content: ArchiveContent,
    /// Whether every file read so far belonged to the requested identity.
    current: bool,
    source: Option<ClassSource>,
    io: &'a dyn ClasspathIo,
}

enum ClassSource {
    JImage(Arc<vlie_binary_archives::jimage::JImage>),
    Jar(
        Box<JarReader<vlie_binary_archives::jar::JarBytes>>,
        Option<ContentHash>,
    ),
    /// A class directory snapshot can verify each class by its own bytes.
    Directory(Option<Arc<DirectorySnapshot>>),
    SuppliedDirectory(Arc<vlie_salsa::ArchiveDirectory>),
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
    io: &dyn ClasspathIo,
) -> std::io::Result<Arc<DirectorySnapshot>> {
    type Slot = Arc<parking_lot::Mutex<Option<Arc<DirectorySnapshot>>>>;
    static SNAPSHOTS: LazyLock<ArchiveMemo<(PathBuf, [u8; 16]), Slot>> =
        LazyLock::new(|| ArchiveMemo::new(64));
    let read = || -> std::io::Result<Arc<DirectorySnapshot>> {
        let (identity, entries) = io.class_directory_snapshot(path)?;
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
    /// Whether all observed bytes agree with the requested content identity.
    pub fn is_current(&self) -> bool {
        self.current
    }

    /// Open a classpath entry lazily under the expected identity.
    pub fn new(path: &'a Path, expected: [u8; 16]) -> Self {
        Self::new_with_io(path, expected, &OS_CLASSPATH_IO)
    }

    /// Open a classpath entry lazily using an explicit classpath I/O port.
    pub fn new_with_io(path: &'a Path, expected: [u8; 16], io: &'a dyn ClasspathIo) -> Self {
        Self::with_content_and_io(path, expected, ArchiveContent::FileSystem, io)
    }

    fn with_content(path: &'a Path, expected: [u8; 16], content: ArchiveContent) -> Self {
        Self::with_content_and_io(path, expected, content, &OS_CLASSPATH_IO)
    }

    fn with_content_and_io(
        path: &'a Path,
        expected: [u8; 16],
        content: ArchiveContent,
        io: &'a dyn ClasspathIo,
    ) -> Self {
        ClassReader {
            path,
            expected,
            content,
            current: true,
            source: None,
            io,
        }
    }

    fn uses_filesystem(&self) -> bool {
        matches!(self.content, ArchiveContent::FileSystem)
    }

    /// Open the supplied immutable archive without reading the filesystem.
    fn open_supplied(path: &Path, content: &ArchiveContent) -> Result<ClassSource, ReadError> {
        match content {
            ArchiveContent::Zip(bytes) if !is_jimage_path(path) => {
                let identity = ContentHash::of_archive_bytes(bytes);
                let archive =
                    vlie_binary_archives::jar::open_archive_bytes(bytes).map_err(ReadError::Jar)?;
                Ok(ClassSource::Jar(
                    Box::new(JarReader::from_archive(archive)),
                    Some(identity),
                ))
            }
            ArchiveContent::Directory(directory) => {
                Ok(ClassSource::SuppliedDirectory(Arc::clone(directory)))
            }
            _ => Err(ReadError::Io(std::io::Error::new(
                std::io::ErrorKind::NotFound,
                "archive unavailable",
            ))),
        }
    }

    /// Open the entry and record the actual archive identity. A path named
    /// `modules` can also be an ordinary class directory.
    fn open(path: &Path, expected: [u8; 16]) -> Result<ClassSource, ReadError> {
        if is_jimage_path(path) {
            return match vlie_binary_archives::jimage::JImage::open_for_hash(path, expected) {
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
    pub fn read(&mut self, class_path: &str) -> Result<Vec<u8>, ReadError> {
        let source = match &mut self.source {
            Some(source) => source,
            None if !matches!(&self.content, ArchiveContent::FileSystem) => self
                .source
                .insert(Self::open_supplied(self.path, &self.content)?),
            None => self.source.insert(Self::open(self.path, self.expected)?),
        };
        match source {
            ClassSource::JImage(image) => {
                self.current &=
                    self.expected == [0; 16] || image.identity().as_bytes() == &self.expected;
                image
                    .read(class_path)
                    .map_err(|error| ReadError::Jdk(error.into()))
            }
            ClassSource::Jar(jar, identity) => {
                self.current &=
                    self.expected == [0; 16] || matches_identity(self.expected, *identity);
                jar.read_class_bytes(class_path).map_err(ReadError::Jar)
            }
            ClassSource::Directory(files) => {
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
                                self.io,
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
            ClassSource::SuppliedDirectory(directory) => {
                let bytes = directory.file(class_path).ok_or_else(|| {
                    ReadError::Io(std::io::Error::new(
                        std::io::ErrorKind::NotFound,
                        "class entry unavailable",
                    ))
                })?;
                if bytes.len() as u64 > MAX_ENTRY_BYTES {
                    return Err(ReadError::Jar(JarReadError::ParseFailed(
                        "class file exceeds size limit".into(),
                    )));
                }
                self.current &= self.expected == [0; 16]
                    || directory.identity().as_bytes() == &self.expected
                    || ContentHash::of_bytes(bytes).as_bytes() == &self.expected;
                Ok(bytes.to_vec())
            }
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
    jdk_release_view_with_io(jdk_image, release, &OS_CLASSPATH_IO)
}

/// Like [`jdk_release_view`], using an explicit [`ClasspathIo`] port.
pub fn jdk_release_view_with_io(
    jdk_image: &Path,
    release: u16,
    io: &dyn ClasspathIo,
) -> Option<PathBuf> {
    let ct_sym = jdk_image.parent()?.join("ct.sym");
    (!index_from_path(&ct_sym, Some(release), io).is_empty()).then_some(ct_sym)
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
    jdk_has_class_at_with_io(entry, classpath, release, fqn, &OS_CLASSPATH_IO)
}

/// Like [`jdk_has_class_at`], using an explicit [`ClasspathIo`] port.
pub fn jdk_has_class_at_with_io(
    entry: &vlie_salsa::JarEntry,
    classpath: &[vlie_salsa::JarEntry],
    release: u16,
    fqn: &str,
    io: &dyn ClasspathIo,
) -> Option<bool> {
    let index = if vlie_binary_archives::jar::is_ct_sym_path(&entry.path) {
        cached_jar_class_index(&entry.path, entry.hash, Some(release))
    } else if entry.jdk_platform {
        let dir = entry.path.parent()?;
        match adjacent_ct_sym(dir, classpath) {
            Some(jar) => cached_jar_class_index(&jar.path, jar.hash, Some(release)),
            None => index_from_path(&dir.join("ct.sym"), Some(release), io),
        }
    } else {
        return None;
    };
    (!index.is_empty()).then(|| index.contains(fqn))
}

/// A JDK release lookup that uses the database's classpath archive source.
pub fn jdk_has_class_at_in(
    db: &dyn Db,
    entry: &vlie_salsa::JarEntry,
    classpath: &[vlie_salsa::JarEntry],
    release: u16,
    fqn: &str,
) -> Option<bool> {
    let (path, hash) = if vlie_binary_archives::jar::is_ct_sym_path(&entry.path) {
        (entry.path.clone(), Some(entry.hash))
    } else if entry.jdk_platform {
        let dir = entry.path.parent()?;
        match adjacent_ct_sym(dir, classpath) {
            Some(jar) => (jar.path.clone(), Some(jar.hash)),
            None => (dir.join("ct.sym"), None),
        }
    } else {
        return None;
    };
    let index = match db.archive_content(&path) {
        ArchiveContent::FileSystem => match hash {
            Some(hash) => cached_jar_class_index(&path, hash, Some(release)),
            None => index_from_path(&path, Some(release), &OS_CLASSPATH_IO),
        },
        content => read_supplied_index(&path, &content, hash.unwrap_or([0; 16]), Some(release)).0,
    };
    (!index.is_empty()).then(|| index.contains(fqn))
}

/// The scanned signature archive beside the JDK runtime image.
fn adjacent_ct_sym<'a>(
    dir: &Path,
    classpath: &'a [vlie_salsa::JarEntry],
) -> Option<&'a vlie_salsa::JarEntry> {
    classpath.iter().find(|jar| {
        vlie_binary_archives::jar::is_ct_sym_path(&jar.path) && jar.path.parent() == Some(dir)
    })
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
    let snapshot = directory_snapshot(root, hash, None, &OS_CLASSPATH_IO)?;
    Ok((
        directory_class_index(snapshot.files.keys().map(String::as_str)),
        Some(snapshot.identity),
    ))
}

fn directory_class_index<'a>(names: impl IntoIterator<Item = &'a str>) -> JarClassIndex {
    let mut index = JarClassIndex::default();
    for rel in names {
        if classpath_service_name(rel).is_none()
            && let Some(stem) = rel.strip_suffix(".class")
        {
            // The index owns its path while the snapshot serves class reads.
            index.insert(stem.replace('/', "."), rel.to_owned());
        }
    }
    index
}

/// Error type for reading class bytes.
#[derive(Debug, thiserror::Error)]
pub enum ReadError {
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("JAR read error: {0}")]
    Jar(JarReadError),
    #[error("JDK read error: {0}")]
    Jdk(vlie_binary_archives::jdk::JdkError),
}
