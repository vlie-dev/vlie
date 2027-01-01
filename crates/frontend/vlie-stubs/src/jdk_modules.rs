// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The JDK's module descriptors, read from the `Module` attribute of each
//! module's `module-info` class (ADR-0410).
//!
//! The runtime image holds one `/<module>/module-info.class` per module, and
//! `lib/ct.sym` one `<releases>/<module>/module-info.sig` per module and
//! release group, so the descriptors are read at the release the classpath's
//! JDK entry serves, as its classes are.

#[cfg(test)]
use std::fs::File;
#[cfg(test)]
use std::io::{BufReader, Read};
use std::path::Path;
use std::sync::{Arc, LazyLock};

#[cfg(test)]
use parking_lot::Mutex;
use rustc_hash::FxHashMap;
use smol_str::SmolStr;
use vlie_salsa::{Db, FileId, JarEntry, JarId, PlatformArchive};

use vlie_core::ContentHash;
use vlie_runtime::archive_memo::ArchiveMemo;

mod descriptor;

pub use descriptor::{
    ModuleDescriptor, ModuleExports, ModuleOpens, ModuleProvides, ModuleRequires,
    module_descriptor_from_class_bytes,
};

/// Keep cached descriptors separate across changes to the decoding rules
/// or the layout of `ModuleDescriptor` and its child types.
const JDK_MODULES_SCHEMA_VERSION: u32 = 7;

/// The decoded JDK module descriptors of `archive`, a `lib/modules` runtime
/// image read as it is or a `lib/ct.sym` read at the release the key names.
///
/// The key carries the archive's content hash from its [`ClasspathInput`]
/// pool entry, so a JDK replaced in place, which the pool records with a new
/// hash, interns a new key and the descriptors are read again. The process
/// memo and the store key the descriptors by the same hash, so neither serves
/// the replaced JDK's.
///
/// [`ClasspathInput`]: vlie_salsa::ClasspathInput
#[salsa::tracked(returns(clone))]
pub fn jdk_module_descriptors_for_archive<'db>(
    db: &'db dyn Db,
    archive: JarId<'db>,
) -> Arc<[ModuleDescriptor]> {
    let path = archive.path(db);
    cached_jdk_module_descriptors(&DescriptorSource {
        path: Path::new(path.as_str()),
        hash: archive.hash(db),
        release: archive.release(db),
    })
}

/// Whether `path` is a JDK runtime image, `lib/modules`.
fn is_runtime_image(path: &Path) -> bool {
    path.file_name().is_some_and(|n| n == "modules")
}

/// The module archive key of pool entry `entry` read at `release`.
fn archive_key<'db>(db: &'db dyn Db, entry: &JarEntry, release: Option<u16>) -> JarId<'db> {
    JarId::new(
        db,
        SmolStr::new(entry.path.to_string_lossy()),
        entry.hash,
        release,
        None,
    )
}

/// The module archive key of the pool's `ct.sym` beside runtime image
/// `image`, read at `release`. The bootstrap puts that `ct.sym` into the pool
/// at each release a compilation names, so the key carries the `ct.sym`'s own
/// content hash; a `ct.sym` the pool doesn't hold is never probed from inside
/// a query, so replacing either file always reaches the descriptor query
/// through the pool's new hash.
fn release_view_key<'db>(
    db: &'db dyn Db,
    jars: &[JarEntry],
    image: &JarEntry,
    release: u16,
) -> Option<JarId<'db>> {
    let dir = image.path.parent()?;
    let ct_sym = jars
        .iter()
        .filter(|e| crate::jar::is_ct_sym_path(&e.path) && e.path.parent() == Some(dir))
        .min_by_key(|e| e.release != Some(release))?;
    let key = archive_key(db, ct_sym, Some(release));
    (ct_sym.release == Some(release) || !jdk_module_descriptors_for_archive(db, key).is_empty())
        .then_some(key)
}

/// The JDK module archive that `platform` resolves to, honoring an explicit
/// Java 9+ `release` override when `platform` is a runtime image. `None` when
/// the classpath pool holds no entry for `platform`, below Java 9, or when
/// `platform` is no JDK module archive.
pub fn jdk_module_archive_for_platform<'db>(
    db: &'db dyn Db,
    platform: &PlatformArchive,
    release: Option<u16>,
) -> Option<JarId<'db>> {
    let jars = db.classpath()?.jars(db);
    let entry = jars.iter().find(|e| e.path == platform.path)?;
    if crate::jar::is_ct_sym_path(&entry.path) {
        let effective = platform.release.or(release)?;
        return (effective >= 9).then(|| archive_key(db, entry, Some(effective)));
    }
    if !is_runtime_image(&entry.path) {
        return None;
    }
    match release {
        Some(r) if r < 9 => None,
        Some(r) => Some(
            release_view_key(db, jars, entry, r).unwrap_or_else(|| archive_key(db, entry, None)),
        ),
        None => Some(archive_key(db, entry, None)),
    }
}

/// The default JDK module archive of the workspace classpath pool: its first
/// `lib/ct.sym` entry at a release of 9 or later, or `lib/modules` image.
fn default_jdk_module_archive(db: &dyn Db) -> Option<JarId<'_>> {
    let jars = db.classpath()?.jars(db);
    jars.iter().find_map(|entry| {
        if crate::jar::is_ct_sym_path(&entry.path) {
            let release = entry.release.filter(|&r| r >= 9)?;
            Some(archive_key(db, entry, Some(release)))
        } else {
            is_runtime_image(&entry.path).then(|| archive_key(db, entry, None))
        }
    })
}

/// The JDK module archive serving Java `release`; `None` selects the
/// workspace's default JDK pool entry.
pub fn jdk_module_archive_for_release(db: &dyn Db, release: Option<u16>) -> Option<JarId<'_>> {
    let Some(target) = release else {
        return default_jdk_module_archive(db);
    };
    if target < 9 {
        return None;
    }
    let jars = db.classpath()?.jars(db);
    // Prefer an exact `ct.sym` pool entry for `target`.
    if let Some(entry) = jars
        .iter()
        .find(|e| crate::jar::is_ct_sym_path(&e.path) && e.release == Some(target))
    {
        return Some(archive_key(db, entry, Some(target)));
    }
    // Otherwise read a pool `ct.sym` at `target`, if it serves `target`. A
    // `ct.sym` the pool doesn't hold is never probed here, so every archive
    // a query reads carries its own pool hash.
    if let Some(key) = jars
        .iter()
        .filter(|e| crate::jar::is_ct_sym_path(&e.path))
        .map(|e| archive_key(db, e, Some(target)))
        .find(|&key| !jdk_module_descriptors_for_archive(db, key).is_empty())
    {
        return Some(key);
    }
    // Host `ct.sym` does not cover `target` (for example a release newer than
    // it holds): fall back to the workspace's default JDK view.
    default_jdk_module_archive(db)
}

/// The JDK module archive `file`'s compilation reads: its
/// `Compilation::platform` first, then `--release` through `ct.sym`, then
/// the workspace default JDK entry.
pub fn jdk_module_archive_for_file(db: &dyn Db, file: FileId) -> Option<JarId<'_>> {
    let versions = vlie_salsa::resolve_target_versions(db, file);
    let release = versions.java_release.then_some(u16::from(versions.java.0));
    if let Some(platform) = db.file_compilations().and_then(|fc| {
        let id = fc.compilation_of(db, file)?;
        fc.compilations(db).get(&id)?.platform.clone()
    }) {
        return jdk_module_archive_for_platform(db, &platform, release);
    }
    jdk_module_archive_for_release(db, release)
}

/// The workspace platform's descriptors at `release`, or its default view
/// for `None`. Files with an explicit platform use [`jdk_module_descriptors_for_file`].
pub fn jdk_module_descriptors_for_release(
    db: &dyn Db,
    release: Option<u16>,
) -> Arc<[ModuleDescriptor]> {
    jdk_module_archive_for_release(db, release).map_or_else(Arc::default, |archive| {
        jdk_module_descriptors_for_archive(db, archive)
    })
}

/// The descriptors of every JDK module as `file`'s compilation sees them,
/// from the archive [`jdk_module_archive_for_file`] selects. Empty when no
/// JDK entry serves modules to it, so every module rule over a JDK module
/// falls back to the missing-fact rule (REQ-9784).
pub fn jdk_module_descriptors_for_file(db: &dyn Db, file: FileId) -> Arc<[ModuleDescriptor]> {
    jdk_module_archive_for_file(db, file).map_or_else(Arc::default, |archive| {
        jdk_module_descriptors_for_archive(db, archive)
    })
}

/// One JDK module archive as its descriptors are cached: the archive, the
/// content hash of its classpath pool entry, and the release it is read at.
struct DescriptorSource<'a> {
    path: &'a Path,
    hash: [u8; 16],
    release: Option<u16>,
}

/// Stable fingerprint of `source`, hashing [`JDK_MODULES_SCHEMA_VERSION`],
/// the archive's path, its pool content hash, the release, and the file's
/// length and nanosecond mtime, so a JDK replaced in place, even with an
/// equal size and mtime, or a schema bump reads the descriptors again.
fn jdk_modules_fingerprint(source: &DescriptorSource<'_>) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    JDK_MODULES_SCHEMA_VERSION.hash(&mut h);
    source.path.to_string_lossy().hash(&mut h);
    source.hash.hash(&mut h);
    source.release.hash(&mut h);
    if let Ok(meta) = std::fs::metadata(source.path) {
        meta.len().hash(&mut h);
        if let Ok(mtime) = meta.modified()
            && let Ok(dur) = mtime.duration_since(std::time::UNIX_EPOCH)
        {
            dur.as_nanos().hash(&mut h);
        }
    }
    h.finish()
}

/// The process memo of decoded descriptors, by `jdk_modules_fingerprint`.
type DescriptorMemo = ArchiveMemo<u64, (Arc<[ModuleDescriptor]>, bool)>;

/// The descriptors of `source` through the process single-flight memo and
/// the store's `decl_index` table under the default cache directory,
/// decoded from the archive on a miss of both.
fn cached_jdk_module_descriptors(source: &DescriptorSource<'_>) -> Arc<[ModuleDescriptor]> {
    static MEMO: LazyLock<DescriptorMemo> = LazyLock::new(|| DescriptorMemo::new(64));
    let cache_dir = crate::disk_cache::default_cache_dir(None);
    crate::timing::measure_decode(|| load_jdk_module_descriptors(source, &MEMO, &cache_dir))
}

/// The descriptors of `source` from `memo`, else from the store under
/// `cache_dir`, else decoded from the archive. A decoded list is queued for
/// the stub cache's writer thread, which persists it outside every Salsa
/// query (REQ-3114).
fn load_jdk_module_descriptors(
    source: &DescriptorSource<'_>,
    memo: &DescriptorMemo,
    cache_dir: &Path,
) -> Arc<[ModuleDescriptor]> {
    let fingerprint = jdk_modules_fingerprint(source);
    memo.get_or_init_if(
        fingerprint,
        || {
            if let Some(cached) =
                crate::disk_cache::read_jdk_module_descriptors(fingerprint, cache_dir)
            {
                return (Arc::from(cached), true);
            }
            let publisher = crate::disk_cache::begin_library_publisher(cache_dir);
            let decoded = decode_jdk_descriptors(source.path, source.release, source.hash);
            let current =
                decoded.complete && crate::queries::matches_identity(source.hash, decoded.identity);
            let descriptors: Arc<[ModuleDescriptor]> = Arc::from(decoded.descriptors);
            if current
                && !descriptors.is_empty()
                && let Some(publisher) = publisher
            {
                crate::cache_writer::queue_jdk_modules(
                    fingerprint,
                    Arc::clone(&descriptors),
                    publisher,
                );
            }
            (descriptors, current)
        },
        |(_, current)| *current,
    )
    .0
}

/// Facts decoded from one image or signature archive, and whether every
/// selected descriptor was readable. A partial list remains transient.
#[derive(Default)]
struct DecodedDescriptors {
    descriptors: Vec<ModuleDescriptor>,
    identity: Option<ContentHash>,
    complete: bool,
}

impl DecodedDescriptors {
    /// A descriptor belongs to the JDK module directory that supplied it.
    /// Keep a malformed list transient without losing healthy siblings.
    fn record(&mut self, module: &str, descriptor: Option<ModuleDescriptor>) {
        match descriptor {
            Some(descriptor) if descriptor.name == module && vlie_salsa::is_java_name(module) => {
                self.descriptors.push(descriptor);
            }
            _ => self.complete = false,
        }
    }
}

/// Decode JDK module descriptors directly from `archive` at `release`.
fn decode_jdk_descriptors(
    archive: &Path,
    release: Option<u16>,
    hash: [u8; 16],
) -> DecodedDescriptors {
    if crate::jar::is_ct_sym_path(archive) {
        release
            .map(|release| read_ct_sym_descriptors(archive, release))
            .unwrap_or_default()
    } else if is_runtime_image(archive) {
        read_jimage_descriptors_with_hash(archive, hash)
    } else {
        DecodedDescriptors::default()
    }
}

fn read_jimage_descriptors_with_hash(image_path: &Path, hash: [u8; 16]) -> DecodedDescriptors {
    let Ok(image) = crate::jimage::JImage::open_for_hash(image_path, hash) else {
        return DecodedDescriptors::default();
    };
    let mut decoded = DecodedDescriptors {
        identity: Some(image.identity()),
        complete: true,
        ..DecodedDescriptors::default()
    };
    for name in image.names() {
        let Some((module, "module-info.class")) =
            name.strip_prefix('/').and_then(|path| path.split_once('/'))
        else {
            continue;
        };
        let descriptor = image
            .read(name)
            .ok()
            .and_then(|bytes| module_descriptor_from_class_bytes(&bytes));
        decoded.record(module, descriptor);
    }
    decoded
}

fn read_ct_sym_descriptors(ct_sym: &Path, release: u16) -> DecodedDescriptors {
    let Some(letter) = crate::jar::ct_sym_release_letter(release) else {
        return DecodedDescriptors::default();
    };
    let Ok((mut archive, identity)) = crate::jar::open_archive_identified(ct_sym) else {
        return DecodedDescriptors::default();
    };
    let mut decoded = DecodedDescriptors {
        identity,
        complete: true,
        ..DecodedDescriptors::default()
    };
    // A `module-info.sig` carries no `ModulePackages` attribute, so a
    // module's packages are the ones its class entries at the release sit
    // in: `<releases>/<module>/<package path>/<Name>.sig`.
    let mut packages: FxHashMap<SmolStr, std::collections::BTreeSet<String>> = FxHashMap::default();
    // Distinct release groups can overlap. Select unique module directories
    // before opening their entries and keep the archive's declaration order.
    let mut indices = FxHashMap::default();
    let mut modules = Vec::new();
    for (index, name) in archive.file_names().enumerate() {
        let Ok(name) = name else {
            decoded.complete = false;
            continue;
        };
        let Some((releases, rest)) = name.split_once('/') else {
            continue;
        };
        if !releases.contains(letter) {
            continue;
        }
        let Some((module, file)) = rest.split_once('/') else {
            continue;
        };
        if file == "module-info.sig" {
            let module = SmolStr::new(module);
            indices
                .entry(module.clone())
                .and_modify(|slot| {
                    *slot = None;
                    decoded.complete = false;
                })
                .or_insert_with(|| {
                    modules.push(module);
                    Some(index)
                });
        } else if let Some((package, _)) = file.rsplit_once('/')
            && file.ends_with(".sig")
        {
            packages
                .entry(SmolStr::new(module))
                .or_default()
                .insert(package.replace('/', "."));
        }
    }
    for module in modules {
        let Some(index) = indices.remove(&module).flatten() else {
            continue;
        };
        let descriptor = archive
            .by_index(index)
            .ok()
            .and_then(|entry| {
                crate::jar::read_bounded(entry, crate::jar::MAX_ENTRY_BYTES, "module descriptor")
                    .ok()
            })
            .and_then(|bytes| module_descriptor_from_class_bytes(&bytes));
        decoded.record(&module, descriptor);
    }
    for descriptor in &mut decoded.descriptors {
        if descriptor.packages.is_empty()
            && let Some(found) = packages.remove(descriptor.name.as_str())
        {
            descriptor.packages = found.into_iter().map(SmolStr::new).collect();
        }
    }
    decoded
}

#[cfg(test)]
mod tests {
    use super::*;

    /// ADR-0410 outcome 2: `java.se` requires `java.sql` transitively, and
    /// `java.sql` requires `java.xml` transitively and exports `java.sql`.
    #[test]
    fn reads_transitive_requires_and_exports_of_jdk_descriptors() {
        let crate::JdkSource::JImage { path } = crate::detect_jdk() else {
            return;
        };
        let descriptors = read_jimage_descriptors_with_hash(&path, [0; 16]).descriptors;
        let find = |name: &str| descriptors.iter().find(|d| d.name == name);
        let se = find("java.se").expect("java.se descriptor");
        assert!(
            se.requires
                .iter()
                .any(|r| r.name == "java.sql" && r.transitive)
        );
        let sql = find("java.sql").expect("java.sql descriptor");
        assert!(
            sql.requires
                .iter()
                .any(|r| r.name == "java.xml" && r.transitive)
        );
        assert!(
            sql.exports
                .iter()
                .any(|e| e.package == "java.sql" && e.targets.is_empty())
        );
        assert!(sql.packages.iter().any(|p| p == "java.sql"));
    }

    /// The run-time image keeps an incubator module out of the default
    /// roots through `ModuleResolution`, which `ct.sym` drops for its JDK's
    /// own release and keeps for older ones, and `ct.sym` marks
    /// `jdk.jsobject` deprecated for removal at release 25.
    #[test]
    fn descriptors_keep_resolution_flags_and_deprecation() {
        let crate::JdkSource::JImage { path } = crate::detect_jdk() else {
            return;
        };
        let image = read_jimage_descriptors_with_hash(&path, [0; 16]).descriptors;
        let find =
            |all: &[ModuleDescriptor], name: &str| all.iter().find(|d| d.name == name).cloned();
        if let Some(vector) = find(&image, "jdk.incubator.vector") {
            assert!(vector.not_resolved_by_default);
        }
        let base = find(&image, "java.base").expect("java.base descriptor");
        assert!(!base.not_resolved_by_default);
        assert_eq!(base.deprecation, crate::Deprecation::None);
        let Some(ct_sym) = crate::jdk_release_view(&path, 25) else {
            return;
        };
        let at_25 = read_ct_sym_descriptors(&ct_sym, 25).descriptors;
        if let Some(ct_sym) = crate::jdk_release_view(&path, 27) {
            let at_27 = read_ct_sym_descriptors(&ct_sym, 27).descriptors;
            if let Some(vector) = find(&at_27, "jdk.incubator.vector") {
                assert!(!vector.not_resolved_by_default);
            }
            if let Some(vector) = find(&at_25, "jdk.incubator.vector") {
                assert!(vector.not_resolved_by_default);
            }
        }
        let jsobject = find(&at_25, "jdk.jsobject").expect("jdk.jsobject at release 25");
        assert_eq!(jsobject.deprecation, crate::Deprecation::ForRemoval);
    }

    /// A `ct.sym` descriptor carries no `ModulePackages` attribute, so its
    /// packages come from the module's class entries at the release.
    #[test]
    fn ct_sym_descriptors_know_their_packages() {
        let crate::JdkSource::JImage { path } = crate::detect_jdk() else {
            return;
        };
        let Some(ct_sym) = crate::jdk_release_view(&path, 25) else {
            return;
        };
        let decoded = read_ct_sym_descriptors(&ct_sym, 25);
        assert!(decoded.complete);
        assert!(
            decoded
                .descriptors
                .iter()
                .all(|module| vlie_salsa::is_java_name(&module.name))
        );
        assert_eq!(
            decoded
                .identity
                .as_ref()
                .map(|identity| *identity.as_bytes()),
            Some(crate::archive_version_fingerprint(&ct_sym))
        );
        let descriptors = decoded.descriptors;
        let sql = descriptors
            .iter()
            .find(|d| d.name == "java.sql")
            .expect("java.sql descriptor");
        assert!(sql.packages.iter().any(|p| p == "java.sql"));
        assert!(!sql.packages.iter().any(|p| p == "java.lang"));
    }

    /// `ct.sym` names the preview annotation
    /// `jdk.internal.PreviewFeature+Annotation`; release 25 previews
    /// `StructuredTaskScope` (JEP 505).
    #[test]
    fn ct_sym_class_marked_preview_is_a_preview_api() {
        let crate::JdkSource::JImage { path } = crate::detect_jdk() else {
            return;
        };
        let Some(ct_sym) = crate::jdk_release_view(&path, 25) else {
            return;
        };
        let file = File::open(&ct_sym).expect("open ct.sym");
        let mut archive = zip::ZipArchive::new(BufReader::new(file)).expect("read ct.sym");
        let mut entry = archive
            .by_name("P/java.base/java/util/concurrent/StructuredTaskScope.sig")
            .expect("StructuredTaskScope at release 25");
        let mut bytes = Vec::new();
        entry.read_to_end(&mut bytes).expect("read entry");
        let stub = crate::parse_class_from_bytes(&bytes).expect("parse");
        assert_eq!(stub.preview, crate::PreviewApi::Preview);
    }

    /// A descriptor list standing for one JDK's, told apart by `name`.
    fn sentinel(name: &str) -> Vec<ModuleDescriptor> {
        vec![ModuleDescriptor {
            name: SmolStr::new(name),
            requires: Vec::new(),
            exports: Vec::new(),
            opens: Vec::new(),
            uses: Vec::new(),
            provides: Vec::new(),
            packages: vec![SmolStr::new(name)],
            deprecation: crate::Deprecation::None,
            not_resolved_by_default: false,
        }]
    }

    /// Two JDKs at one path with an equal size and mtime differ only in the
    /// content hash of their pool entries, and the hash keys both the store
    /// and the process memo: a cold memo reads each JDK's own descriptors
    /// from the store, and a warm one keeps serving each its own.
    #[test]
    fn the_content_hash_keys_the_memo_and_the_store() {
        let tmp = tempfile::TempDir::new().unwrap();
        // Queries read only a cache that someone holds open.
        let _lease = crate::open_stub_cache_at(tmp.path()).unwrap();
        let path = Path::new("/replaced-in-place/lib/modules");
        let first = DescriptorSource {
            path,
            hash: [1; 16],
            release: None,
        };
        let second = DescriptorSource {
            path,
            hash: [2; 16],
            release: None,
        };
        assert_ne!(
            jdk_modules_fingerprint(&first),
            jdk_modules_fingerprint(&second)
        );
        for (source, name) in [(&first, "first.jdk"), (&second, "second.jdk")] {
            crate::disk_cache::write_jdk_module_descriptors(
                jdk_modules_fingerprint(source),
                &sentinel(name),
                tmp.path(),
            )
            .unwrap();
        }

        let memo = DescriptorMemo::new(64);
        for _ in 0..2 {
            assert_eq!(
                &*load_jdk_module_descriptors(&first, &memo, tmp.path()),
                sentinel("first.jdk").as_slice()
            );
            assert_eq!(
                &*load_jdk_module_descriptors(&second, &memo, tmp.path()),
                sentinel("second.jdk").as_slice()
            );
        }
    }

    #[test]
    fn module_identity_matches_the_unique_release_directory() {
        use std::io::Write;
        let tmp = tempfile::TempDir::new().unwrap();
        let path = tmp.path().join("ct.sym");
        for (other, count, complete) in [
            ("P/wrong/module-info.sig", 1, false),
            ("OP/api/module-info.sig", 0, false),
            ("O/api/module-info.sig", 1, true),
        ] {
            let mut zip = zip::ZipWriter::new(File::create(&path).unwrap());
            for name in ["P/api/module-info.sig", other] {
                zip.start_file(name, zip::write::SimpleFileOptions::default())
                    .unwrap();
                zip.write_all(include_bytes!(
                    "../../../../tests/crates/vlie-stubs-tests/tests/fixtures/modules/api/module-info.class"
                ))
                .unwrap();
            }
            zip.finish().unwrap();
            let decoded = read_ct_sym_descriptors(&path, 25);
            assert_eq!(
                (decoded.descriptors.len(), decoded.complete),
                (count, complete),
                "{other}"
            );
        }
    }

    #[test]
    fn incomplete_ct_sym_descriptor_list_is_not_cached() {
        use std::io::Write;
        let tmp = tempfile::TempDir::new().unwrap();
        let path = tmp.path().join("ct.sym");
        let mut zip = zip::ZipWriter::new(File::create(&path).unwrap());
        let options = zip::write::SimpleFileOptions::default();
        zip.start_file("P/api/module-info.sig", options).unwrap();
        zip.write_all(include_bytes!(
            "../../../../tests/crates/vlie-stubs-tests/tests/fixtures/modules/api/module-info.class"
        ))
        .unwrap();
        zip.start_file("P/broken/module-info.sig", options).unwrap();
        zip.write_all(b"broken module descriptor").unwrap();
        zip.finish().unwrap();
        let source = DescriptorSource {
            path: &path,
            hash: crate::archive_version_fingerprint(&path),
            release: Some(25),
        };
        let memo = DescriptorMemo::new(64);
        let decoded = load_jdk_module_descriptors(&source, &memo, tmp.path());
        assert_eq!(decoded.len(), 1);
        assert_eq!(decoded[0].name, "api");
        let (stored, _) =
            memo.get_or_init(jdk_modules_fingerprint(&source), || (Arc::default(), false));
        assert!(
            stored.is_empty(),
            "a partial descriptor list must not occupy the cache slot"
        );
    }

    /// The production path: a cold load decodes the JDK and queues the list
    /// for the stub cache's writer thread, whose flush puts it in the store,
    /// and a later process, with a cold memo, reads it from the store rather
    /// than decoding the archive again.
    #[test]
    fn a_cold_load_is_written_off_thread_and_reloaded_from_the_store() {
        let crate::JdkSource::JImage { path } = crate::detect_jdk() else {
            vlie_fixtures::testing::lacks("a JDK (JAVA_HOME)", false);
            return;
        };
        let tmp = tempfile::TempDir::new().unwrap();
        // Queries read only a cache that someone holds open.
        let _lease = crate::open_stub_cache_at(tmp.path()).unwrap();
        let source = DescriptorSource {
            path: &path,
            hash: crate::archive_version_fingerprint(&path),
            release: None,
        };
        let fingerprint = jdk_modules_fingerprint(&source);

        let decoded = load_jdk_module_descriptors(&source, &DescriptorMemo::new(64), tmp.path());
        assert!(decoded.iter().any(|d| d.name == "java.base"));
        crate::drain_stub_cache();
        let stored = crate::disk_cache::read_jdk_module_descriptors(fingerprint, tmp.path())
            .expect("the writer thread persists the decoded descriptors");
        assert_eq!(stored.as_slice(), &*decoded);

        // The store's entry, not the archive, serves a cold memo: replace it
        // and the next process sees the replacement.
        crate::disk_cache::write_jdk_module_descriptors(
            fingerprint,
            &sentinel("from.the.store"),
            tmp.path(),
        )
        .unwrap();
        let reloaded = load_jdk_module_descriptors(&source, &DescriptorMemo::new(64), tmp.path());
        assert_eq!(&*reloaded, sentinel("from.the.store").as_slice());
    }

    /// A JDK replaced in place keeps its path, and the classpath pool records
    /// it with a new hash, so the descriptor query runs again rather than
    /// serving the replaced JDK's descriptors; an unchanged pool reuses them.
    #[test]
    fn a_jdk_replaced_in_place_reruns_the_descriptor_query() {
        use salsa::Setter;
        use vlie_core::Language;
        use vlie_salsa::{ClasspathInput, TestDb};

        let logs: Arc<Mutex<Option<Vec<String>>>> = Arc::new(Mutex::new(None));
        let mut db = TestDb::with_logs(logs.clone());
        let (_, file) = db.add_file_at("A.java", "class A {}\n", Language::Java);
        let image = std::path::PathBuf::from("/replaced-jdk/lib/modules");
        let classpath =
            ClasspathInput::new(db.db(), Arc::from([JarEntry::new(image.clone(), [1; 16])]));
        db.db_mut().set_classpath(classpath);
        db.seal_workspace();
        let executions = |logs: &Mutex<Option<Vec<String>>>| {
            logs.lock()
                .replace(Vec::new())
                .unwrap_or_default()
                .iter()
                .filter(|event| event.contains("jdk_module_descriptors_for_archive"))
                .count()
        };

        *logs.lock() = Some(Vec::new());
        jdk_module_descriptors_for_file(db.db(), file);
        assert_eq!(executions(&logs), 1, "the first read decodes the archive");
        jdk_module_descriptors_for_file(db.db(), file);
        assert_eq!(executions(&logs), 0, "an unchanged pool reuses the memo");

        classpath
            .set_jars(db.db_mut())
            .to(Arc::from([JarEntry::new(image, [2; 16])]));
        jdk_module_descriptors_for_file(db.db(), file);
        assert_eq!(
            executions(&logs),
            1,
            "a new archive hash must read the descriptors again"
        );
    }

    /// A `ct.sym` replaced in place beside an unchanged runtime image gets a
    /// new hash in the pool, and the descriptor key is the `ct.sym`'s own
    /// pool entry, so the descriptors of its release are read again.
    #[test]
    fn a_ct_sym_replaced_beside_an_unchanged_image_reruns_the_descriptor_query() {
        use salsa::Setter;
        use std::collections::BTreeMap;
        use vlie_core::{JavaVersion, Language, TargetVersions};
        use vlie_salsa::{ClasspathInput, LanguageVersions, TestDb};

        let logs: Arc<Mutex<Option<Vec<String>>>> = Arc::new(Mutex::new(None));
        let mut db = TestDb::with_logs(logs.clone());
        let (_, file) = db.add_file_at("A.java", "class A {}\n", Language::Java);
        let image = JarEntry::new("/replaced-ct-sym/lib/modules".into(), [1; 16]);
        let ct_sym = |hash| JarEntry::at_release("/replaced-ct-sym/lib/ct.sym".into(), hash, 17);
        let classpath = ClasspathInput::new(db.db(), Arc::from([image.clone(), ct_sym([5; 16])]));
        db.db_mut().set_classpath(classpath);
        let at_17 = TargetVersions {
            java: JavaVersion(17),
            java_release: true,
            ..TargetVersions::default()
        };
        let versions = LanguageVersions::new(
            db.db(),
            BTreeMap::from([(file, at_17)]),
            TargetVersions::default(),
        );
        db.db_mut().set_language_versions(versions);
        db.seal_workspace();
        let executions = |logs: &Mutex<Option<Vec<String>>>| {
            logs.lock()
                .replace(Vec::new())
                .unwrap_or_default()
                .iter()
                .filter(|event| event.contains("jdk_module_descriptors_for_archive"))
                .count()
        };

        *logs.lock() = Some(Vec::new());
        let key = jdk_module_archive_for_file(db.db(), file).expect("ct.sym at 17");
        assert_eq!(
            key.hash(db.db()),
            [5; 16],
            "the key is the ct.sym's own entry"
        );
        jdk_module_descriptors_for_file(db.db(), file);
        assert_eq!(executions(&logs), 1);

        classpath
            .set_jars(db.db_mut())
            .to(Arc::from([image, ct_sym([6; 16])]));
        let key = jdk_module_archive_for_file(db.db(), file).expect("ct.sym at 17");
        assert_eq!(key.hash(db.db()), [6; 16]);
        jdk_module_descriptors_for_file(db.db(), file);
        assert_eq!(
            executions(&logs),
            1,
            "a replaced ct.sym must read its descriptors again"
        );
    }

    /// Per-file `--release` selection returns the `ct.sym` descriptors for
    /// that compilation's release (and empty below Java 9), while mutating the
    /// `LanguageVersions` Salsa input invalidates and serves the updated
    /// release view.
    #[test]
    fn selects_jdk_module_descriptors_per_file_release_and_platform() {
        use salsa::Setter;
        use std::collections::BTreeMap;
        use vlie_core::{JavaVersion, Language, TargetVersions};
        use vlie_salsa::{ClasspathInput, JarEntry, LanguageVersions, TestDb};

        let crate::JdkSource::JImage { path } = crate::detect_jdk() else {
            vlie_fixtures::testing::lacks("a JDK (JAVA_HOME)", false);
            return;
        };
        if crate::jdk_release_view(&path, 17).is_none()
            || crate::jdk_release_view(&path, 25).is_none()
        {
            vlie_fixtures::testing::lacks("ct.sym serving releases 17 and 25", false);
            return;
        }

        let mut db = TestDb::new();
        let (_, f_rel17) = db.add_file_at("rel17/A.java", "class A {}\n", Language::Java);
        let (_, f_rel25) = db.add_file_at("rel25/B.java", "class B {}\n", Language::Java);
        let (_, f_rel8) = db.add_file_at("rel8/C.java", "class C {}\n", Language::Java);
        let (_, f_image) = db.add_file_at("img/D.java", "class D {}\n", Language::Java);

        // The pool holds the runtime image and, as the bootstrap adds it for
        // each release a compilation names, `ct.sym` at 17 and 25.
        let jdk_entry = JarEntry::new(path.clone(), crate::archive_version_fingerprint(&path));
        let ct_sym = crate::jdk_release_view(&path, 25).expect("ct.sym at 25");
        let ct_sym_hash = crate::archive_version_fingerprint(&ct_sym);
        let cp = ClasspathInput::new(
            db.db(),
            Arc::from([
                jdk_entry,
                JarEntry::at_release(ct_sym.clone(), ct_sym_hash, 17),
                JarEntry::at_release(ct_sym, ct_sym_hash, 25),
            ]),
        );
        db.db_mut().set_classpath(cp);

        let rel_ver = |v: u8| TargetVersions {
            java: JavaVersion(v),
            java_release: true,
            ..TargetVersions::default()
        };
        let versions = LanguageVersions::new(
            db.db(),
            BTreeMap::from([
                (f_rel17, rel_ver(17)),
                (f_rel25, rel_ver(25)),
                (f_rel8, rel_ver(8)),
            ]),
            TargetVersions::default(),
        );
        db.db_mut().set_language_versions(versions);
        db.seal_workspace();

        let d17 = jdk_module_descriptors_for_file(db.db(), f_rel17);
        let d25 = jdk_module_descriptors_for_file(db.db(), f_rel25);
        let d8 = jdk_module_descriptors_for_file(db.db(), f_rel8);
        let d_img = jdk_module_descriptors_for_file(db.db(), f_image);
        assert!(Arc::ptr_eq(
            &d17,
            &jdk_module_descriptors_for_release(db.db(), Some(17))
        ));

        let base_exports = |all: &[ModuleDescriptor], pkg: &str| {
            all.iter()
                .find(|m| m.name == "java.base")
                .is_some_and(|m| m.exports.iter().any(|e| e.package == pkg))
        };
        // `java.lang.foreign` became final in Java 22, so release 17 lacks it
        // while release 25 exports it.
        assert!(!base_exports(&d17, "java.lang.foreign"));
        assert!(base_exports(&d25, "java.lang.foreign"));
        assert!(d8.is_empty(), "Java 8 has no JPMS modules");

        // Runtime image retains `DO_NOT_RESOLVE_BY_DEFAULT` on incubator
        // modules, whereas `ct.sym` drops `ModuleResolution` for its own
        // release.
        if let Some(vec_img) = d_img.iter().find(|m| m.name == "jdk.incubator.vector") {
            assert!(vec_img.not_resolved_by_default);
        }

        // Mutating `LanguageVersions` from release 17 to release 25 must
        // invalidate and return the release 25 descriptors.
        versions.set_overrides(db.db_mut()).to(BTreeMap::from([
            (f_rel17, rel_ver(25)),
            (f_rel25, rel_ver(25)),
            (f_rel8, rel_ver(8)),
        ]));
        let d17_updated = jdk_module_descriptors_for_file(db.db(), f_rel17);
        assert!(base_exports(&d17_updated, "java.lang.foreign"));
    }
}
