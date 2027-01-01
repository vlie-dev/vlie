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
use std::sync::Arc;

use rustc_hash::FxHashSet;
use vlie_store::{PublisherLease, Table};

#[cfg(test)]
pub(crate) use crate::cache_lifecycle::clear_cache;
pub use crate::cache_lifecycle::{
    LibraryCacheLease, clear_library_cache, compact_library_cache, library_cache_status,
    open_stub_cache, open_stub_cache_at,
};
pub(crate) use crate::cache_lifecycle::{
    begin_library_publisher, open_library_store, opened_library_session_lease, opened_library_store,
};

use vlie_binary_declarations::class_stub::ClassStub;
use vlie_binary_archives::jar::JarClassIndex;
use vlie_binary_archives::ModuleDescriptor;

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
// 93: `PossiblyNull` of FindBugs and the annotations of RxJava 2, the Android
//     tools and Vert.x state a nullability.
// 94: a stub keeps every annotation that states a nullability or mutability,
//     not the prevailing one alone, and every default annotation of a class.
//     A parameter whose annotations state nothing takes the class's default,
//     and an annotation of an array's element isn't one of the array.
pub(crate) const CACHE_FORMAT_VERSION: u32 = 94;

/// The value format of the archive class indexes in `decl_index`. The
/// index's schema and stub format versions are part of each index key, so
/// this changes only with the table's layout.
// 56: multi-release indexes ignore versioned entries below Java 9 and
// consult only the main manifest section for the multi-release flag.
// 58: an index holds the source sets of a composite metadata archive.
// 59: class entries store only their archive paths.
pub(crate) const DECL_INDEX_FORMAT_VERSION: u32 = 59;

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
    let Some(reader) = opened_library_store(cache_dir) else {
        return Ok(None);
    };
    Ok(reader.store().get(Table::Stubs, &stub_key(&jar_hash, fqn)))
}

/// One class stub queued for persistence under its archive hash and optional
/// classpath location identity.
pub(crate) struct StubEntry<'a> {
    pub(crate) location: Option<[u8; 16]>,
    pub(crate) hash: [u8; 16],
    pub(crate) fqn: &'a str,
    pub(crate) stub: &'a ClassStub,
}

/// One archive class index queued for persistence under its archive hash,
/// target release, and optional classpath location identity.
pub(crate) struct ArchiveIndexEntry<'a> {
    pub(crate) location: Option<[u8; 16]>,
    pub(crate) hash: [u8; 16],
    pub(crate) release: Option<u16>,
    pub(crate) index: &'a JarClassIndex,
}

/// Write every stub of `stubs`, each with its archive hash and class
/// entry path, to the cache in one write transaction (REQ-3114).
#[cfg(test)]
pub(crate) fn write_class_stubs_to_cache(
    stubs: &[([u8; 16], &str, &ClassStub)],
    cache_dir: &Path,
) -> Result<(), CacheError> {
    let lease = open_library_store(cache_dir)?;
    let publisher = lease.publisher()?;
    let entries: Vec<_> = stubs
        .iter()
        .map(|&(hash, fqn, stub)| StubEntry {
            location: None,
            hash,
            fqn,
            stub,
        })
        .collect();
    write_class_stubs_with_leases(&entries, vec![publisher])
}

/// Write `stubs` under mandatory `publishers` (all belonging to one open
/// library store) in one write transaction, pruning any retirement markers
/// that no remaining publisher lease can still need.
///
/// Each entry carries its optional classpath location identity; on commit,
/// `Writer::archive_publishable` rejects entries whose content is retired or
/// whose location is already registered to a different content hash.
pub(crate) fn write_class_stubs_with_leases(
    stubs: &[StubEntry<'_>],
    publishers: Vec<PublisherLease>,
) -> Result<(), CacheError> {
    let Some(first) = publishers.first() else {
        return Ok(());
    };
    let store = Arc::clone(first.store());
    store.publish_with_leases(publishers, |w| {
        for entry in stubs {
            if w.archive_publishable(entry.location.as_ref(), &entry.hash)? {
                w.put(Table::Stubs, &stub_key(&entry.hash, entry.fqn), entry.stub)?;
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
    let lease = open_library_store(cache_dir).map_err(std::io::Error::other)?;
    let valid: FxHashSet<_> = valid_hashes.iter().copied().collect();
    lease
        .store()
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

/// The cached class index of the archive with this content and target release.
pub(crate) fn read_archive_index(hash: &[u8; 16], release: Option<u16>) -> Option<JarClassIndex> {
    let reader = opened_library_store(&default_cache_dir(None))?;
    reader
        .store()
        .get(Table::DeclIndex, &archive_index_key(hash, release))
}

/// The cached JDK module descriptors with `fingerprint` in the cache under
/// `cache_dir`.
pub(crate) fn read_jdk_module_descriptors(
    fingerprint: u64,
    cache_dir: &Path,
) -> Option<Vec<ModuleDescriptor>> {
    let reader = opened_library_store(cache_dir)?;
    reader
        .store()
        .get(Table::DeclIndex, &jdk_modules_key(fingerprint))
}

/// Cache the JDK module descriptors with `fingerprint` under `cache_dir` in
/// one write transaction. Only the stub cache's writer thread calls it, so no
/// Salsa query writes the store (REQ-3114).
#[cfg(test)]
pub(crate) fn write_jdk_module_descriptors(
    fingerprint: u64,
    descriptors: &[ModuleDescriptor],
    cache_dir: &Path,
) -> Result<(), CacheError> {
    let lease = open_library_store(cache_dir)?;
    let publisher = lease.publisher()?;
    write_jdk_module_descriptors_with_lease(fingerprint, descriptors, publisher)
}

/// Cache JDK module descriptors under a mandatory `publisher` lease, releasing
/// it on commit or error.
pub(crate) fn write_jdk_module_descriptors_with_lease(
    fingerprint: u64,
    descriptors: &[ModuleDescriptor],
    publisher: PublisherLease,
) -> Result<(), CacheError> {
    let key = jdk_modules_key(fingerprint);
    // Encode the shared slice with the Vec layout expected by the reader.
    let value = rkyv::with::With::<_, rkyv::with::AsVec>::cast(&descriptors);
    publisher.publish(|w| w.put(Table::DeclIndex, &key, value))?;
    Ok(())
}

/// Write every one of `indexes`, each an archive's location identity, content
/// hash, target release and class index, under mandatory `publishers` (all
/// belonging to one open library store) in one transaction (REQ-3114). An
/// index of retired or superseded content is skipped.
pub(crate) fn write_archive_indexes_with_leases(
    indexes: &[ArchiveIndexEntry<'_>],
    publishers: Vec<PublisherLease>,
) -> Result<(), CacheError> {
    let Some(first) = publishers.first() else {
        return Ok(());
    };
    let store = Arc::clone(first.store());
    store.publish_with_leases(publishers, |w| {
        for entry in indexes {
            if w.archive_publishable(entry.location.as_ref(), &entry.hash)? {
                w.put(
                    Table::DeclIndex,
                    &archive_index_key(&entry.hash, entry.release),
                    entry.index,
                )?;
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

/// The 16-byte location identity for a classpath archive path, shared by
/// [`record_archives`] and queued archive writes so commit transactions can
/// reject stale snapshots whose location has moved on.
pub(crate) fn archive_location(path: &Path) -> [u8; 16] {
    *vlie_core::ContentHash::of_bytes(path.as_os_str().as_encoded_bytes()).as_bytes()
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
        .map(|e| (archive_location(&e.path), e.hash))
        .collect();
    if !archives.is_empty() {
        let lease = open_library_store(cache_dir)?;
        if !lease.store().archives_registered(&archives) {
            lease.store().write(|w| w.update_archives(&archives))?;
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
    vlie_core::user_cache_dir().join("stubs")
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

    /// REQ-3526: a layout change to either value requires a new shared
    /// cache format and a matching fingerprint.
    #[test]
    fn wire_snapshot() {
        use vlie_binary_declarations::class_stub::{KotlinClassInfo, MemberKind, MemberStub, TypeRef};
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
            (94, 59, 7_160_608_510_108_094_130)
        );
    }

    #[test]
    fn an_archive_index_locates_the_complete_annotated_stub() {
        let bytes = include_bytes!(
            "../../../../tests/crates/vlie-binary-library-tests/tests/fixtures/nullability/Contested.class"
        );
        let stub = vlie_class_file::parse_class_from_bytes(bytes).unwrap();
        let hash = *vlie_core::ContentHash::of_bytes(bytes).as_bytes();
        let dir = default_cache_dir(None);
        let path = "Contested.class";
        let mut index = JarClassIndex::default();
        index.insert(stub.fqn.to_string(), path.into());
        let lease = open_library_store(&dir).unwrap();
        let entry = ArchiveIndexEntry {
            location: None,
            hash,
            release: Some(17),
            index: &index,
        };
        write_archive_indexes_with_leases(&[entry], vec![lease.publisher().unwrap()]).unwrap();
        write_class_stub_to_cache(hash, path, &stub, &dir).unwrap();

        let stored = read_archive_index(&hash, Some(17)).unwrap();
        let entry = stored.class_path_for("Contested").unwrap();
        assert_eq!(
            read_class_stub_from_cache(hash, entry, &dir).unwrap(),
            Some(stub)
        );
    }

    #[test]
    fn unreadable_class_stubs_round_trip() {
        use vlie_binary_declarations::class_stub::UnreadableClass;

        let tmp = TempDir::new().unwrap();
        let _lease = open_library_store(tmp.path()).unwrap();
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
        let _lease = crate::open_stub_cache();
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
        let hash = *vlie_runtime::hash_archive(&original).unwrap().as_bytes();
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
        let lease = open_library_store(dir).unwrap();
        let store = lease.store();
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
        // A publisher started before the last path changed holds a publisher lease.
        let delayed = lease.publisher().unwrap();
        record_archives(dir, &[entry("copy", 3)]).unwrap();
        assert!(!present([1; 16]));
        assert!(store.write(|w| w.archive_retired(&[1; 16])).unwrap());
        // The delayed batch arrives after eviction and is rejected, pruning its marker.
        let stale = ClassStub::new("A".into());
        write_class_stubs_with_leases(
            &[StubEntry {
                location: None,
                hash: [1; 16],
                fqn: "A",
                stub: &stale,
            }],
            vec![delayed],
        )
        .unwrap();
        assert!(!present([1; 16]));
        assert!(!store.write(|w| w.archive_retired(&[1; 16])).unwrap());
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
        let _lease = open_library_store(cache_dir).unwrap();
        let jar_hash = [1u8; 16];

        let mut stub = ClassStub::new(SmolStr::from("java.lang.String"));
        stub.members.push(vlie_binary_declarations::class_stub::MemberStub {
            name: "jvmMember".into(),
            ..Default::default()
        });
        stub.members.push(vlie_binary_declarations::class_stub::MemberStub {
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
        let lease = open_library_store(&cache_dir).unwrap();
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
            "../../../../tests/crates/vlie-binary-library-tests/tests/fixtures/modules/api/module-info.class"
        ))
        .unwrap();
        write_jdk_module_descriptors(7, std::slice::from_ref(&descriptor), &cache_dir).unwrap();
        assert_eq!(
            read_jdk_module_descriptors(7, &cache_dir),
            Some(vec![descriptor])
        );
        drop(lease);
        assert!(opened_library_store(&cache_dir).is_none());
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
        let _lease = open_library_store(cache_dir).unwrap();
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
        let _lease = open_library_store(cache_dir).unwrap();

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
        let lease = open_library_store(&dir).unwrap();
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
        let format_dir = lease.store().path().to_path_buf();
        let writer = std::fs::File::options()
            .read(true)
            .write(true)
            .open(format_dir.join("writer.lock"))
            .unwrap();
        writer.try_lock().unwrap();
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
        let peer_lease = std::fs::File::open(format_dir.join("recovery.lock")).unwrap();
        peer_lease.try_lock_shared().unwrap();
        drop(lease);
        assert!(matches!(
            compact_library_cache(),
            Err(vlie_store::StoreError::ReadOnly { .. })
        ));
        assert!(matches!(
            clear_cache(&alias),
            Err(vlie_store::StoreError::ReadOnly { .. })
        ));
        peer_lease.unlock().unwrap();
        assert!(!compact_library_cache().unwrap().missing);
        assert!(library_cache_status().unwrap().last_compaction.is_some());
        let lease = open_library_store(&dir).unwrap();
        assert!(
            read_class_stub_from_cache(hash, "Maintenance", &dir)
                .unwrap()
                .is_some()
        );
        drop(lease);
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
        let _lease = open_library_store(&cache_dir).unwrap();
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

    #[test]
    fn library_cache_lease_retires_when_dropped_and_reopens_cleanly() {
        let tmp = TempDir::new().unwrap();
        let cache_dir = tmp.path();
        let lease = open_library_store(cache_dir).unwrap();
        let weak = Arc::downgrade(lease.store());
        let stub = ClassStub::new(SmolStr::from("p.Leased"));
        write_class_stub_to_cache([9; 16], "p.Leased", &stub, cache_dir).unwrap();

        let reader = opened_library_store(cache_dir).expect("live reader lease");
        drop(lease);
        assert!(weak.upgrade().is_some(), "reader lease keeps store alive");
        assert_eq!(
            read_class_stub_from_cache([9; 16], "p.Leased", cache_dir).unwrap(),
            Some(stub.clone())
        );

        drop(reader);
        assert!(
            weak.upgrade().is_none(),
            "idle store retires once last lease drops"
        );
        assert!(opened_library_store(cache_dir).is_none());
        assert!(!vlie_store::compact(cache_dir).unwrap().missing);

        let reopened = open_library_store(cache_dir).unwrap();
        assert_eq!(
            read_class_stub_from_cache([9; 16], "p.Leased", cache_dir).unwrap(),
            Some(stub)
        );
        drop(reopened);
    }
}
