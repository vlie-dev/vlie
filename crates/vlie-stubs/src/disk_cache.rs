// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The library cache: class stubs and archive class indexes, kept in the
//! persistent store (ADR-0434).
//!
//! Each parsed `ClassStub` is one value of the store's `stubs` table, keyed by
//! the archive's content hash and the class path, so an archive whose content
//! changes gets new keys and its old entries are dropped by
//! [`invalidate_stale_cache`]. Each archive's class index is one value of the
//! `decl_index` table, keyed by the archive's content and target release. The store is shared
//! by every process using the same cache directory, and its write transactions
//! commit atomically, so a reader never sees a half-written entry.

use crate::queries::INDEX_SCHEMA_VERSION;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Weak};

use parking_lot::Mutex;
use rustc_hash::{FxBuildHasher, FxHashMap, FxHashSet};
use vlie_store::{Store, Table};

use crate::class_stub::ClassStub;
use crate::jar::JarClassIndex;
use crate::jdk_modules::ModuleDescriptor;

// The value format of the `stubs` table. Bump it when the archived
// `ClassStub` layout changes so entries from older layouts are skipped.
//
// 1-2: array descriptors parse to `TypeRef::Array`.
// 3: method `Signature` attributes give unerased types.
// 4: a bounded method type parameter no longer desyncs the signature parser.
// 5: `TypeRef::Generic` keeps a class-type signature's type arguments.
// 6: the class `Signature` attribute's superclass and interfaces keep theirs.
// 7: JVM bridge methods are filtered out.
// 8: the encoding moved from `bincode` to `postcard`.
// 9: `MemberKind::Method` gained `is_vararg`, and `KotlinClassInfo` gained
//    `companion_object_name` and `is_file_facade`.
// 10-25: a field's generic type, `throws`, constructor access, synthetic
//     members dropped, member-type access, permitted subclasses, inner
//     classes of generic classes, `ConstantValue`, record components,
//     `is_inner`, constructor `is_vararg`, `? super` arguments, the Unicode
//     path field, deprecation, value-based classes, preview APIs,
//     `@Documented` and `@SafeVarargs` members.
// 26: `MemberKind` gained `Property`, built from `@Metadata`, in place of the
//     synthetic field, getter and setter a decoded property used to add
//     (REQ-9890).
// 27: a signature's type variable is a `TypeRef::TypeVariable`, where a
//     version-26 stub holds it as a bare class name.
// 28: a method stub keeps `@jdk.internal.javac.Restricted` (`restricted`).
// 29: a class stub marks an anonymous class (`is_anonymous`); on another
//     line of work, 29 to 31 added the three fields below one at a time.
// 32: a class stub holds `is_anonymous`, what it marks
//     `@jdk.internal.RequiresIdentity` (`requires_identity`), why javac
//     can't read it (`unreadable`) and `ct.sym`'s `jdk.Profile+Annotation`
//     (`profile`) together, so no stub of an earlier layout decodes.
// 33: on two lines of work, a class stub gained what javac's `ClassReader`
//     notes while reading it (`read_notes`), keeping a class file of a
//     version javac rejects as unreadable in place of dropping it; and,
//     apart, its `@Supported*` processor annotations (`processor_support`)
//     and the constant its `getName()` returns (`constant_name`), with
//     `unreadable` naming an interface class file older than 52.0 with a
//     method body.
// 34: a class stub holds both of 33's additions, so neither 33 decodes.
// 35: a Kotlin class's metadata function sets the visibility of its own
//     overload's class-file method, not the first method of its name, so a
//     stub decoded at 34 keeps the wrong visibility.
// 43: a class stub holds an annotation interface's `@Target`
//     (`annotation_targets`); 36 to 42 are left to other lines of work.
// 44: a class stub's read notes hold the enum constants its annotations
//     name (`annotation_enum_constants`).
// 45: an array parameter of a generic signature ends at its element type,
//     where 44 read the next array parameter's `[` as another dimension.
// 46: a class stub's read notes give each enum constant's annotation
//     interface, the annotation interfaces given a value
//     (`annotation_types`) and the class's `@Retention` (`retention`).
// 47: a class stub leaves out the static initializer, `<clinit>`, so a stub
//     decoded at 46 still lists it as a method.
// 48: a class stub's `unreadable` no longer holds a version javac 25
//     rejects, which each use now judges against its compiling JDK, so a
//     stub decoded at 47 still rejects a JDK 26 or 27 class file.
// 49: synthetic `ct.sym` stubs clear `read_notes.major`/`minor` to 0 so
//     their host-JDK header version is never judged against an older
//     toolchain's `java_compiler` (BUG-1011).
// 50: Kotlin metadata enrichment updates existing bytecode `<init>` members
//     in place rather than appending duplicate 0-arg constructors (BUG-1027).
// 51: non-static inner-class `<init>` descriptors strip the leading synthetic
//     enclosing-instance (`this$0`) parameter when no generic `Signature`
//     attribute is present (#969).
// 52: Kotlin `@Metadata` constructor enrichment matches bytecode `<init>`
//     members by JVM descriptor or parameter count instead of positional zip
//     (#969).
// 53: an inner class's Kotlin constructor matches its `<init>` without the
//     enclosing instance, and `@RequiresIdentity` parameter indices count
//     that instance before dropping it (#969).
// 54: each member records whether its signature is polymorphic.
// 55: stubs are checked rkyv archives.
// 56: Kotlin member metadata includes value parameters and calls-in-place contracts.
// 57: method signatures retain Java and Kotlin parameter names.
// 58: cached ct.sym stubs omit the synthetic host class-file version.
// 59: Kotlin metadata uses structured declarations, types and contracts.
// 60: a value class's `f-impl` bridge no longer stands for the member `f`.
// 61: `KotlinClassInfo` records that a class's metadata did not decode
//     (`metadata_undecoded`), so its missing facts are not read as empty.
// 62: an archive index holds the source sets of a composite metadata archive.
// 63: a method without `MethodParameters` takes its parameter names from the
//     class file's `LocalVariableTable`.
// 64: an interface's default methods are marked `is_default`, and a class
//     stub records its `SourceFile` attribute.
// 65: a named context parameter is no longer also a legacy context receiver.
// 66: `ClassStub` and `MemberStub` record Java nullability/mutability
//     annotation provenance for Kotlin mode-aware enhancement.
// 67: `KotlinEffect` guards non-zero `ProtoBuf.Effect.condition_kind` values.
// 68: Kotlin declaration annotations include binary-retained JVM annotations.
// 69-70: Kotlin metadata enrichment no longer pairs an unmatched explicit JVM
//        descriptor onto a sibling overload or emits `DeprecationLevel.HIDDEN`
//        functions with no visible JVM method, while preserving non-deprecated
//        synthetic `reified inline` functions for Kotlin callers.
// 71: Kotlin property metadata includes the getter contract.
// 72: Kotlin metadata fragments omit hidden-deprecated members and accessors.
// 73: Kotlin enum stubs include the generated entries property.
// 74: `ClassStub.nullability_default_annotation` retains `@NullUnmarked` FQNs.
// 75: `ClassStub.enclosing_class` records lexical enclosing class FQNs from
//     `InnerClasses` / `EnclosingMethod` metadata.
// 76: Kotlin accessors carry annotations and declarations record hidden API_VERSION requirements.
// 77: Kotlin hidden API_VERSION requirements retain patch versions and decode klib accessor annotations.
// 78: a class stub holds the member classes its `InnerClasses` declares
//     (`member_classes`).
// 79: unreadable stubs distinguish parse failures from rejected declarations.
// 80: a class stub holds the names of its class file's annotations
//     (`class_annotations`).
// 81: discarded deprecated methods are kept as `kotlin_only` members, which
//     `MemberStub` records.
// 82: Kotlin metadata reconciliation pairs relocated bytecode descriptors via
//     erased Kotlin types and package-prefix relocation without duplicating
//     metadata-only methods.
// 83: read notes leave out the JDK's own markers under `jdk.internal`, which
//     a stub decoded at 82 still names as annotations.
// 84: a value class's instance method that bridges to its static `-impl` is
//     the Kotlin function's one member.
// 85: retain structural candidates of ambiguous Kotlin function reconciliation.
// 86: KotlinType records raw_class_id when a class segment contains a literal '$'.
// 87: class_annotations preserves '$' in JVM binary annotation names.
// 88: reject overflowing or malformed generic signatures and metadata varints.
// 89: cache only class bytes verified against their archive identity.
// 90: explicit unknown Java nullability retains its qualifier provenance.
// 91: verify JImage index and resource bytes against their opened identity.
// 92: verified ZIP directories, checked class data and Kotlin metadata.
pub(crate) const CACHE_FORMAT_VERSION: u32 = 92;

/// The value format of the archive class indexes in `decl_index`. The
/// index's schema and stub format versions are part of each index key, so
/// this changes only with the table's layout.
// 56: multi-release indexes ignore versioned entries below Java 9 and
// consult only the main manifest section for the multi-release flag.
// 58: an index holds the source sets of a composite metadata archive.
// 59: class entries store only their archive paths.
const DECL_INDEX_FORMAT_VERSION: u32 = 59;

/// Error type for cache operations.
#[derive(Debug, thiserror::Error)]
pub enum CacheError {
    /// The file system refused the operation.
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    /// The persistent store refused the operation.
    #[error("stub store error: {0}")]
    Store(#[from] vlie_store::StoreError),
}

/// The stores this process opened and brought to this build's table
/// versions, by cache directory.
fn ready_stores() -> &'static Mutex<FxHashMap<PathBuf, Weak<Store>>> {
    static READY: Mutex<FxHashMap<PathBuf, Weak<Store>>> =
        Mutex::new(FxHashMap::with_hasher(FxBuildHasher));
    &READY
}

/// The store at `cache_dir`, opened and brought to this build's table
/// versions once per process. Opening writes the store (its tables, its
/// format and each table version's use), so only code outside every Salsa
/// query calls it: [`open_stub_cache`], the stub cache's writer thread, and
/// the cache's maintenance calls (REQ-3114).
pub(crate) fn open_library_store(cache_dir: &Path) -> Result<Arc<Store>, CacheError> {
    if let Some(store) = opened_library_store(cache_dir) {
        return Ok(store);
    }
    let store = Store::shared(cache_dir)?;
    store.use_table_version(Table::Stubs, CACHE_FORMAT_VERSION)?;
    store.use_table_version(Table::DeclIndex, DECL_INDEX_FORMAT_VERSION)?;
    let key = cache_dir.canonicalize()?;
    let mut ready = ready_stores().lock();
    ready.retain(|_, store| store.strong_count() > 0);
    ready.insert(key, Arc::downgrade(&store));
    ready.insert(cache_dir.to_path_buf(), Arc::downgrade(&store));
    Ok(store)
}

/// The store at `cache_dir` when this process already opened it, else
/// `None`. A read inside a Salsa query goes through it, so the read neither
/// opens nor writes the store; a store no one opened yet reads as empty, and
/// the writer thread opens it with its first write.
pub(crate) fn opened_library_store(cache_dir: &Path) -> Option<Arc<Store>> {
    {
        let mut ready = ready_stores().lock();
        if let Some(store) = ready.get(cache_dir).and_then(Weak::upgrade) {
            return Some(store);
        }
        ready.retain(|_, store| store.strong_count() > 0);
        if ready.is_empty() {
            return None;
        }
    }
    let key = cache_dir.canonicalize().ok()?;
    let mut ready = ready_stores().lock();
    let store = ready.get(&key).and_then(Weak::upgrade)?;
    ready.insert(cache_dir.to_path_buf(), Arc::downgrade(&store));
    Some(store)
}

/// Open the library cache under the default cache directory, outside every
/// Salsa query, so the queries that read stubs, archive indexes and JDK
/// module descriptors read it from their first call. A process calls it
/// once it knows its classpath and before it analyzes anything; the cache
/// is best effort, so a store that can't be opened leaves the queries to
/// decode the archives (REQ-3114).
pub fn open_stub_cache() {
    let dir = default_cache_dir(None);
    if let Err(e) = open_library_store(&dir) {
        tracing::debug!("the library cache at {} didn't open: {e}", dir.display());
    }
}

/// Read a `ClassStub` from the cache.
///
/// Returns `Ok(None)` if the cache holds no entry for the class.
pub fn read_class_stub_from_cache(
    jar_hash: [u8; 16],
    fqn: &str,
    cache_dir: &Path,
) -> Result<Option<ClassStub>, CacheError> {
    // Nothing to serve, and a read must not bring a cache directory into
    // existence just by looking at it.
    let Some(store) = opened_library_store(cache_dir) else {
        return Ok(None);
    };
    Ok(store.get(Table::Stubs, &stub_key(&jar_hash, fqn)))
}

/// Write every stub of `stubs`, each with its archive hash and class
/// entry path, to the cache in one write transaction (REQ-3114).
pub(crate) fn write_class_stubs_to_cache(
    stubs: &[([u8; 16], &str, &ClassStub)],
    cache_dir: &Path,
) -> Result<(), CacheError> {
    let store = open_library_store(cache_dir)?;
    store.write(|w| {
        for (hash, fqn, stub) in stubs {
            if !w.archive_retired(hash)? {
                w.put(Table::Stubs, &stub_key(hash, fqn), *stub)?;
            }
        }
        Ok(())
    })?;
    Ok(())
}

/// Drop every cached stub whose archive hash is not in `valid_hashes`.
pub fn invalidate_stale_cache(cache_dir: &Path, valid_hashes: &[[u8; 16]]) -> std::io::Result<()> {
    if !cache_dir.exists() {
        return Ok(());
    }
    let store = open_library_store(cache_dir).map_err(std::io::Error::other)?;
    let valid: FxHashSet<_> = valid_hashes.iter().copied().collect();
    store
        .write(|w| {
            for table in [Table::Stubs, Table::DeclIndex] {
                w.retain(table, |key| {
                    key.get(..16).is_some_and(|hash| valid.contains(hash))
                })?;
            }
            Ok(())
        })
        .map_err(std::io::Error::other)
}

/// Maintain the cache without holding the readiness registry across I/O.
fn maintain_library<R>(
    cache_dir: &Path,
    operation: impl FnOnce(&Path) -> Result<R, vlie_store::StoreError>,
) -> Result<R, vlie_store::StoreError> {
    let ready_path = opened_library_store(cache_dir).map(|store| store.path().to_path_buf());
    let result = operation(cache_dir);
    if let Some(path) = ready_path
        && result.is_err()
        && !matches!(&result, Err(vlie_store::StoreError::Corrupt { .. }))
        && opened_library_store(cache_dir).is_none()
        && path.join("data.mdb").is_file()
        && !path.join("corrupt").exists()
    {
        // A refused recovery lease can close an idle local environment.
        // Restore its readiness outside query execution, without
        // recreating a cleared cache or recovering a quarantined mapping.
        if let Err(error) = open_library_store(cache_dir) {
            tracing::debug!(%error, "could not restore library cache readiness");
        }
    }
    result
}

/// Drop every cached stub and archive index.
///
/// # Errors
/// Returns a store error when maintenance fails.
pub fn clear_cache(cache_dir: &Path) -> Result<(), vlie_store::StoreError> {
    maintain_library(cache_dir, vlie_store::clear)
}

/// Inspect the shared library cache.
///
/// # Errors
/// Returns a store error when inspection fails.
pub fn library_cache_status() -> Result<vlie_store::StoreStatus, vlie_store::StoreError> {
    vlie_store::inspect(&default_cache_dir(None))
}

/// Clear the shared library cache.
///
/// # Errors
/// Returns an error when maintenance fails.
pub fn clear_library_cache() -> Result<(), vlie_store::StoreError> {
    clear_cache(&default_cache_dir(None))
}

/// Physically compact the shared library cache.
///
/// # Errors
/// Returns a store error when maintenance fails.
pub fn compact_library_cache() -> Result<vlie_store::CompactReport, vlie_store::StoreError> {
    maintain_library(&default_cache_dir(None), vlie_store::compact)
}

/// The cached class index of the archive with this content and target release.
pub(crate) fn read_archive_index(hash: &[u8; 16], release: Option<u16>) -> Option<JarClassIndex> {
    let store = opened_library_store(&default_cache_dir(None))?;
    store.get(Table::DeclIndex, &archive_index_key(hash, release))
}

/// The cached JDK module descriptors with `fingerprint` in the cache under
/// `cache_dir`.
pub(crate) fn read_jdk_module_descriptors(
    fingerprint: u64,
    cache_dir: &Path,
) -> Option<Vec<ModuleDescriptor>> {
    let store = opened_library_store(cache_dir)?;
    store.get(Table::DeclIndex, &jdk_modules_key(fingerprint))
}

/// Cache the JDK module descriptors with `fingerprint` under `cache_dir` in
/// one write transaction. Only the stub cache's writer thread calls it, so no
/// Salsa query writes the store (REQ-3114).
pub(crate) fn write_jdk_module_descriptors(
    fingerprint: u64,
    descriptors: &[ModuleDescriptor],
    cache_dir: &Path,
) -> Result<(), CacheError> {
    let store = open_library_store(cache_dir)?;
    let key = jdk_modules_key(fingerprint);
    // Encode the shared slice with the Vec layout expected by the reader.
    let value = rkyv::with::With::<_, rkyv::with::AsVec>::cast(&descriptors);
    store.write(|w| w.put(Table::DeclIndex, &key, value))?;
    Ok(())
}

/// Write every one of `indexes`, each an archive's content hash, target
/// release and class index, to the shared user cache in one transaction
/// (REQ-3114). An index of content a classpath scan retired is skipped.
pub(crate) fn write_archive_indexes(
    indexes: &[([u8; 16], Option<u16>, &JarClassIndex)],
) -> Result<(), CacheError> {
    let store = open_library_store(&default_cache_dir(None))?;
    store.write(|w| {
        for (hash, release, index) in indexes {
            if !w.archive_retired(hash)? {
                w.put(Table::DeclIndex, &archive_index_key(hash, *release), *index)?;
            }
        }
        Ok(())
    })?;
    Ok(())
}

/// The `stubs` key of one class: its archive's hash, then its entry path.
fn stub_key(jar_hash: &[u8; 16], fqn: &str) -> Vec<u8> {
    vlie_store::archive_key(jar_hash, fqn)
}

pub(crate) fn archive_index_key(hash: &[u8; 16], release: Option<u16>) -> Vec<u8> {
    archive_index_key_of(hash, release, INDEX_SCHEMA_VERSION, CACHE_FORMAT_VERSION)
}

/// [`archive_index_key`] for the index schema `index_schema` and the stub
/// format `stub_format`. The content hash leads, so retiring an archive
/// deletes its indexes by prefix; both versions follow, so an index of
/// another build's layout is never read back (REQ-3526).
fn archive_index_key_of(
    hash: &[u8; 16],
    release: Option<u16>,
    index_schema: u32,
    stub_format: u32,
) -> Vec<u8> {
    let mut key = hash.to_vec();
    if let Some(release) = release {
        key.extend_from_slice(&release.to_be_bytes());
    }
    key.extend_from_slice(&index_schema.to_be_bytes());
    key.extend_from_slice(&stub_format.to_be_bytes());
    key
}

fn jdk_modules_key(fingerprint: u64) -> Vec<u8> {
    let mut key = b"jdk_modules:".to_vec();
    key.extend_from_slice(&fingerprint.to_be_bytes());
    key
}

/// Reconcile the shared cache with newly observed classpath content.
///
/// # Errors
/// Returns a cache error if the update cannot be committed.
pub fn record_archives(
    cache_dir: &Path,
    entries: &[vlie_salsa::JarEntry],
) -> Result<(), CacheError> {
    let archives: Vec<_> = entries
        .iter()
        .filter(|e| e.hash != [0; 16])
        .map(|e| {
            (
                *vlie_common::ContentHash::of_bytes(e.path.as_os_str().as_encoded_bytes())
                    .as_bytes(),
                e.hash,
            )
        })
        .collect();
    if !archives.is_empty() {
        let store = open_library_store(cache_dir)?;
        if !store.archives_registered(&archives) {
            store.write(|w| w.update_archives(&archives))?;
        }
    }
    Ok(())
}

/// Return the default cache directory for the current project.
///
/// Falls back to XDG cache directory if no project root is known.
pub fn default_cache_dir(project_root: Option<&Path>) -> PathBuf {
    if let Some(root) = project_root {
        root.join(".vlie").join("cache").join("stubs")
    } else {
        xdg_cache_dir()
    }
}

#[cfg(not(test))]
fn xdg_cache_dir() -> PathBuf {
    vlie_common::user_cache_dir().join("stubs")
}

#[cfg(test)]
fn xdg_cache_dir() -> PathBuf {
    use std::sync::OnceLock;
    static TEST_CACHE_DIR: OnceLock<tempfile::TempDir> = OnceLock::new();
    TEST_CACHE_DIR
        .get_or_init(|| {
            tempfile::Builder::new()
                .prefix("vlie-stubs-test-")
                .tempdir()
                .expect("create isolated stub cache tempdir")
        })
        .path()
        .join("stubs")
}

#[cfg(test)]
mod tests {
    use super::*;
    use smol_str::SmolStr;
    use tempfile::TempDir;

    fn write_class_stub_to_cache(
        jar_hash: [u8; 16],
        fqn: &str,
        stub: &ClassStub,
        cache_dir: &Path,
    ) -> Result<(), CacheError> {
        write_class_stubs_to_cache(&[(jar_hash, fqn, stub)], cache_dir)
    }

    #[test]
    fn wire_snapshot() {
        use crate::class_stub::{KotlinClassInfo, MemberKind, MemberStub, TypeRef};
        let mut stub = ClassStub::new("pkg.LongClassName".into());
        stub.superclass = Some(TypeRef::Single("java.lang.Object".into()));
        stub.interfaces
            .push(TypeRef::Single("java.lang.Runnable".into()));
        stub.members.push(MemberStub {
            name: "run".into(),
            kind: MemberKind::Method {
                is_static: false,
                is_default: false,
                is_vararg: false,
            },
            ..Default::default()
        });
        stub.ambiguous_kotlin_function_members.push(0);
        stub.kotlin_info = Some(KotlinClassInfo {
            module_name: Some("fixture".into()),
            is_data: true,
            ..Default::default()
        });
        stub.read_notes.major = 65;
        stub.annotation_targets = Some(vec!["TYPE".into()]);
        let mut index = JarClassIndex::default();
        index.insert(stub.fqn.to_string(), "pkg/LongClassName.class".into());
        let bytes = rkyv::to_bytes::<rkyv::rancor::Error>(&(stub, index)).unwrap();
        assert_eq!(
            (
                CACHE_FORMAT_VERSION,
                DECL_INDEX_FORMAT_VERSION,
                xxhash_rust::xxh3::xxh3_64(&bytes)
            ),
            (92, 59, 11_222_008_568_943_231_057)
        );
    }

    #[test]
    fn unreadable_class_stubs_round_trip() {
        use crate::class_stub::UnreadableClass;

        let tmp = TempDir::new().unwrap();
        let jar_hash = [1; 16];
        for (fqn, path, unreadable) in [
            (
                "pkg.Broken",
                "pkg/Broken.class",
                UnreadableClass::ParseFailed("class file too small".into()),
            ),
            (
                "pkg.Rejected",
                "pkg/Rejected.class",
                UnreadableClass::Rejected("default method found in version 51.0 classfile".into()),
            ),
        ] {
            let mut stub = ClassStub::new(fqn.into());
            stub.unreadable = Some(unreadable);
            write_class_stub_to_cache(jar_hash, path, &stub, tmp.path()).unwrap();
            assert_eq!(
                read_class_stub_from_cache(jar_hash, path, tmp.path()).unwrap(),
                Some(stub)
            );
        }
    }

    /// REQ-3526: an index stored by a build with another index schema or
    /// stub format is under another key, so it is never read back.
    #[test]
    fn an_archive_index_key_follows_both_layout_versions() {
        let key = archive_index_key(&[1; 16], Some(8));
        for (schema, format) in [
            (INDEX_SCHEMA_VERSION - 1, CACHE_FORMAT_VERSION),
            (INDEX_SCHEMA_VERSION, CACHE_FORMAT_VERSION - 1),
        ] {
            assert_ne!(key, archive_index_key_of(&[1; 16], Some(8), schema, format));
        }
        assert!(key.starts_with(&[1; 16]));
    }

    #[test]
    fn identical_archives_share_a_persisted_release_index() {
        use std::io::Write;

        let db = vlie_salsa::VlieDatabase::new();
        let tmp = TempDir::new().unwrap();
        let original = tmp.path().join("original.jar");
        // The class name is new on every run, so is the content hash, and no
        // entry an earlier run left in the shared cache can answer the read.
        let name = tmp.path().file_name().unwrap().to_string_lossy();
        let name = name.trim_start_matches('.');
        let mut zip = zip::ZipWriter::new(std::fs::File::create(&original).unwrap());
        zip.start_file(
            format!("p/{name}.class"),
            zip::write::SimpleFileOptions::default(),
        )
        .unwrap();
        zip.write_all(b"class").unwrap();
        zip.finish().unwrap();
        let copy = tmp.path().join("copy.jar");
        std::fs::copy(&original, &copy).unwrap();
        let hash = *vlie_common::ContentHash::of_archive(&original)
            .unwrap()
            .as_bytes();
        let read = |path| {
            let entry = vlie_salsa::JarEntry::at_release(path, hash, 17);
            crate::jar_class_index(&db, entry.jar_id(&db))
        };
        let index = read(original);
        assert!(!index.is_empty());
        assert!(std::sync::Arc::ptr_eq(&index, &read(copy)));
        crate::drain_stub_cache();
        assert!(read_archive_index(&hash, Some(17)).unwrap() == *index);
    }

    #[test]
    fn replacing_an_archive_preserves_other_paths_and_evicts_all_releases() {
        let tmp = TempDir::new().unwrap();
        let dir = tmp.path();
        let store = open_library_store(dir).unwrap();
        let entry = |name: &str, hash| vlie_salsa::JarEntry::new(dir.join(name), [hash; 16]);
        record_archives(dir, &[entry("a", 1), entry("copy", 1), entry("other", 2)]).unwrap();
        for hash in [[1; 16], [2; 16]] {
            write_class_stub_to_cache(hash, "A", &ClassStub::new("A".into()), dir).unwrap();
            for release in [None, Some(8), Some(17)] {
                store
                    .write(|w| {
                        w.put(
                            Table::DeclIndex,
                            &archive_index_key(&hash, release),
                            &JarClassIndex::default(),
                        )?;
                        w.put(
                            Table::DeclIndex,
                            &crate::symbol_cache::archive_symbols_key(&hash, release, None),
                            &crate::library_symbols::LibrarySymbolIndex::default(),
                        )
                    })
                    .unwrap();
            }
        }
        let present = |hash| {
            let stub = read_class_stub_from_cache(hash, "A", dir)
                .unwrap()
                .is_some();
            for release in [None, Some(8), Some(17)] {
                assert_eq!(
                    store
                        .get::<JarClassIndex>(Table::DeclIndex, &archive_index_key(&hash, release))
                        .is_some(),
                    stub
                );
                assert_eq!(
                    store
                        .get::<crate::library_symbols::LibrarySymbolIndex>(
                            Table::DeclIndex,
                            &crate::symbol_cache::archive_symbols_key(&hash, release, None),
                        )
                        .is_some(),
                    stub
                );
            }
            stub
        };
        record_archives(dir, &[entry("a", 3)]).unwrap();
        assert!(present([1; 16]));
        record_archives(dir, &[entry("copy", 3)]).unwrap();
        assert!(!present([1; 16]));
        // A batch queued before the last path changed can arrive after eviction.
        write_class_stub_to_cache([1; 16], "A", &ClassStub::new("A".into()), dir).unwrap();
        assert!(!present([1; 16]));
        assert!(present([2; 16]));
        invalidate_stale_cache(dir, &[[3; 16]]).unwrap();
        assert!(!present([2; 16]));
        // A checkout can bring back exactly the same bytes.
        record_archives(dir, &[entry("a", 1)]).unwrap();
        write_class_stub_to_cache([1; 16], "A", &ClassStub::new("A".into()), dir).unwrap();
        assert!(
            read_class_stub_from_cache([1; 16], "A", dir)
                .unwrap()
                .is_some()
        );
    }

    #[test]
    fn write_and_read_class_stub() {
        let tmp = TempDir::new().unwrap();
        let cache_dir = tmp.path();
        let jar_hash = [1u8; 16];

        let mut stub = ClassStub::new(SmolStr::from("java.lang.String"));
        stub.members.push(crate::class_stub::MemberStub {
            name: "jvmMember".into(),
            ..Default::default()
        });
        stub.members.push(crate::class_stub::MemberStub {
            name: "kotlinMember".into(),
            kotlin_only: true,
            ..Default::default()
        });
        write_class_stub_to_cache(jar_hash, "java.lang.String", &stub, cache_dir).unwrap();

        let found = read_class_stub_from_cache(jar_hash, "java.lang.String", cache_dir)
            .unwrap()
            .unwrap();
        assert_eq!(found.fqn, "java.lang.String");
        assert_eq!(found.members, stub.members);
    }

    #[test]
    fn read_missing_returns_none() {
        let tmp = TempDir::new().unwrap();
        let cache_dir = tmp.path();
        let jar_hash = [1u8; 16];

        let result = read_class_stub_from_cache(jar_hash, "java.lang.Object", cache_dir).unwrap();
        assert!(result.is_none());
    }

    /// REQ-3114: a cold read, of a cache directory this process hasn't
    /// opened, neither opens nor writes its store, whichever table it
    /// reads, so a query reading the cache stays pure; once the store is
    /// opened outside every query, the same reads serve what it holds.
    #[test]
    fn a_cold_read_never_opens_the_store() {
        let tmp = TempDir::new().unwrap();
        let cache_dir = tmp.path().join("cold");
        std::fs::create_dir_all(&cache_dir).unwrap();

        assert!(
            read_class_stub_from_cache([3; 16], "p.Cold", &cache_dir)
                .unwrap()
                .is_none()
        );
        assert!(read_jdk_module_descriptors(7, &cache_dir).is_none());
        assert!(opened_library_store(&cache_dir).is_none());
        assert_eq!(
            std::fs::read_dir(&cache_dir).unwrap().count(),
            0,
            "a cold read must not create the store's files"
        );

        let stub = ClassStub::new(SmolStr::from("p.Cold"));
        write_class_stub_to_cache([3; 16], "p.Cold", &stub, &cache_dir).unwrap();
        write_jdk_module_descriptors(7, &[], &cache_dir).unwrap();
        assert!(opened_library_store(&cache_dir).is_some());
        assert!(
            read_class_stub_from_cache([3; 16], "p.Cold", &cache_dir)
                .unwrap()
                .is_some()
        );
        assert_eq!(read_jdk_module_descriptors(7, &cache_dir), Some(Vec::new()));
        let descriptor = crate::jdk_modules::module_descriptor_from_class_bytes(include_bytes!(
            "../tests/fixtures/modules/api/module-info.class"
        ))
        .unwrap();
        write_jdk_module_descriptors(7, std::slice::from_ref(&descriptor), &cache_dir).unwrap();
        assert_eq!(
            read_jdk_module_descriptors(7, &cache_dir),
            Some(vec![descriptor])
        );
    }

    #[test]
    fn a_read_does_not_create_the_cache_directory() {
        let tmp = TempDir::new().unwrap();
        let cache_dir = tmp.path().join("absent");

        let result = read_class_stub_from_cache([1; 16], "A", &cache_dir).unwrap();
        assert!(result.is_none());
        assert!(!cache_dir.exists());
    }

    /// REQ-1155: an archive whose hash is no longer on the classpath loses
    /// its entries, and the others keep theirs.
    #[test]
    fn invalidate_stale_cache_removes_old() {
        let tmp = TempDir::new().unwrap();
        let cache_dir = tmp.path();
        let (kept, dropped) = ([1u8; 16], [2u8; 16]);

        write_class_stub_to_cache(kept, "A", &ClassStub::new(SmolStr::from("A")), cache_dir)
            .unwrap();
        write_class_stub_to_cache(dropped, "B", &ClassStub::new(SmolStr::from("B")), cache_dir)
            .unwrap();

        invalidate_stale_cache(cache_dir, &[[4; 16], kept, kept]).unwrap();

        assert!(
            read_class_stub_from_cache(kept, "A", cache_dir)
                .unwrap()
                .is_some()
        );
        assert!(
            read_class_stub_from_cache(dropped, "B", cache_dir)
                .unwrap()
                .is_none()
        );
    }

    #[test]
    fn clear_cache_drops_every_stub() {
        let tmp = TempDir::new().unwrap();
        let cache_dir = tmp.path();
        write_class_stub_to_cache([3; 16], "A", &ClassStub::new(SmolStr::from("A")), cache_dir)
            .unwrap();

        clear_cache(cache_dir).unwrap();
        assert!(vlie_store::inspect(cache_dir).unwrap().missing);
        open_library_store(cache_dir).unwrap();

        assert!(
            read_class_stub_from_cache([3; 16], "A", cache_dir)
                .unwrap()
                .is_none()
        );
    }

    #[test]
    fn library_maintenance_wrappers_preserve_reads_on_failure() {
        let dir = default_cache_dir(None);
        let hash = [19; 16];
        write_class_stub_to_cache(
            hash,
            "Maintenance",
            &ClassStub::new(SmolStr::from("Maintenance")),
            &dir,
        )
        .unwrap();
        let status = library_cache_status().unwrap();
        assert_eq!(status.tables["stubs"].entries, 1);
        let alias = dir.join("..").join(dir.file_name().unwrap());
        let store = opened_library_store(&dir).unwrap();
        assert!(matches!(
            clear_cache(&alias),
            Err(vlie_store::StoreError::ReadOnly { .. })
        ));
        assert!(matches!(
            clear_library_cache(),
            Err(vlie_store::StoreError::ReadOnly { .. })
        ));
        assert!(matches!(
            compact_library_cache(),
            Err(vlie_store::StoreError::ReadOnly { .. })
        ));
        assert!(
            read_class_stub_from_cache(hash, "Maintenance", &dir)
                .unwrap()
                .is_some()
        );
        let writer = std::fs::File::options()
            .read(true)
            .write(true)
            .open(store.path().join("writer.lock"))
            .unwrap();
        writer.try_lock().unwrap();
        drop(store);
        assert!(matches!(
            library_cache_status(),
            Err(vlie_store::StoreError::ReadOnly { .. })
        ));
        assert!(matches!(
            clear_library_cache(),
            Err(vlie_store::StoreError::ReadOnly { .. })
        ));
        assert!(matches!(
            compact_library_cache(),
            Err(vlie_store::StoreError::ReadOnly { .. })
        ));
        assert!(
            read_class_stub_from_cache(hash, "Maintenance", &dir)
                .unwrap()
                .is_some()
        );
        writer.unlock().unwrap();
        let store = opened_library_store(&dir).unwrap();
        let lease = std::fs::File::open(store.path().join("recovery.lock")).unwrap();
        lease.try_lock_shared().unwrap();
        drop(store);
        assert!(matches!(
            compact_library_cache(),
            Err(vlie_store::StoreError::ReadOnly { .. })
        ));
        assert!(
            read_class_stub_from_cache(hash, "Maintenance", &dir)
                .unwrap()
                .is_some()
        );
        assert!(matches!(
            clear_cache(&alias),
            Err(vlie_store::StoreError::ReadOnly { .. })
        ));
        assert!(
            read_class_stub_from_cache(hash, "Maintenance", &dir)
                .unwrap()
                .is_some()
        );
        lease.unlock().unwrap();
        assert!(!compact_library_cache().unwrap().missing);
        assert!(library_cache_status().unwrap().last_compaction.is_some());
        open_library_store(&dir).unwrap();
        assert!(
            read_class_stub_from_cache(hash, "Maintenance", &dir)
                .unwrap()
                .is_some()
        );
        clear_library_cache().unwrap();
        assert!(library_cache_status().unwrap().missing);
        assert!(
            read_class_stub_from_cache(hash, "Maintenance", &dir)
                .unwrap()
                .is_none()
        );
        write_class_stub_to_cache(
            hash,
            "Maintenance",
            &ClassStub::new(SmolStr::from("Maintenance")),
            &dir,
        )
        .unwrap();
        clear_cache(&alias).unwrap();
        assert!(library_cache_status().unwrap().missing);
    }

    #[test]
    fn default_cache_dir_with_project() {
        let dir = default_cache_dir(Some(Path::new("/my/project")));
        assert!(
            dir.as_os_str()
                .to_string_lossy()
                .contains(".vlie/cache/stubs")
        );
    }

    /// Concurrent writes of one entry must survive: the entry reads back as the
    /// stub that was written, never as a mix of two writers' bytes.
    #[test]
    fn concurrent_writes_of_one_entry_stay_readable() {
        let tmp = TempDir::new().unwrap();
        let cache_dir = tmp.path().to_path_buf();
        let jar_hash = [7u8; 16];

        std::thread::scope(|s| {
            for _ in 0..8 {
                let dir = cache_dir.clone();
                s.spawn(move || {
                    let stub = ClassStub::new(SmolStr::from("java.lang.String"));
                    write_class_stub_to_cache(jar_hash, "java.lang.String", &stub, &dir).unwrap();
                });
            }
        });

        let found = read_class_stub_from_cache(jar_hash, "java.lang.String", &cache_dir)
            .unwrap()
            .expect("the entry must exist and deserialize");
        assert_eq!(found.fqn, "java.lang.String");
    }
}
