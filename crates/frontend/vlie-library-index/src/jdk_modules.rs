// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The JDK's module descriptors, read from the `Module` attribute of each
//! module's `module-info` class (ADR-0410).
//!
//! The runtime image holds one `/<module>/module-info.class` per module, and
//! `lib/ct.sym` one `<releases>/<module>/module-info.sig` per module and
//! release group, so the descriptors are read at the release the classpath's
//! JDK entry serves, as its classes are.

use std::path::Path;
use std::sync::{Arc, LazyLock};

use smol_str::SmolStr;
use vlie_salsa::{Db, FileId, JarEntry, JarId, PlatformArchive};

use vlie_runtime::archive_memo::ArchiveMemo;

use vlie_binary_archives::module_descriptor::{ModuleDescriptor, decode_jdk_descriptors};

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
    if let Some(reader) = db.classpath_reader()
        && let Some(selected) = crate::queries::reader_release_entries(
            reader,
            Path::new(path.as_str()),
            archive.release(db),
        )
    {
        let mut descriptors = Vec::new();
        for (base_rel, actual_entry) in selected {
            let trimmed = base_rel.strip_prefix('/').unwrap_or(&base_rel);
            let is_module_info =
                trimmed == "module-info.class" || trimmed.ends_with("/module-info.class");
            if !is_module_info {
                continue;
            }
            if let Some(bytes) = reader.read_entry(Path::new(path.as_str()), &actual_entry)
                && let Some(desc) = vlie_binary_archives::module_descriptor_from_class_bytes(&bytes)
            {
                descriptors.push(desc);
            }
        }
        descriptors.sort_by(|a, b| a.name.cmp(&b.name));
        return Arc::from(descriptors);
    }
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
        .filter(|e| {
            vlie_binary_archives::jar::is_ct_sym_path(&e.path) && e.path.parent() == Some(dir)
        })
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
    if vlie_binary_archives::jar::is_ct_sym_path(&entry.path) {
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
        if vlie_binary_archives::jar::is_ct_sym_path(&entry.path) {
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
        .find(|e| vlie_binary_archives::jar::is_ct_sym_path(&e.path) && e.release == Some(target))
    {
        return Some(archive_key(db, entry, Some(target)));
    }
    // Otherwise read a pool `ct.sym` at `target`, if it serves `target`. A
    // `ct.sym` the pool doesn't hold is never probed here, so every archive
    // a query reads carries its own pool hash.
    if let Some(key) = jars
        .iter()
        .filter(|e| vlie_binary_archives::jar::is_ct_sym_path(&e.path))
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
pub struct DescriptorSource<'a> {
    pub path: &'a Path,
    pub hash: [u8; 16],
    pub release: Option<u16>,
}

/// Stable fingerprint of `source`, hashing `JDK_MODULES_SCHEMA_VERSION`,
/// the archive's path, its pool content hash, the release, and the file's
/// length and nanosecond mtime, so a JDK replaced in place, even with an
/// equal size and mtime, or a schema bump reads the descriptors again.
pub fn jdk_modules_fingerprint(source: &DescriptorSource<'_>) -> u64 {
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
pub type DescriptorMemo = ArchiveMemo<u64, (Arc<[ModuleDescriptor]>, bool)>;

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
pub fn load_jdk_module_descriptors(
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
