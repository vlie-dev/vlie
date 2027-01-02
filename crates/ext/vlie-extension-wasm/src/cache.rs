// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Disk cache for compiled WebAssembly components.

use std::fmt::Write as _;
use std::fs;
use std::fs::OpenOptions;
use std::hash::Hash;
use std::hash::Hasher;
use std::io;
use std::io::Read;
use std::io::Write;
use std::path::Path;
use std::path::PathBuf;

use sha2::Digest;
use sha2::Sha256;
use tempfile::NamedTempFile;
use wasmtime::Engine;
use wasmtime::ModuleVersionStrategy;
use wasmtime::component::Component;

/// Domain tag separating cache key digests from other SHA-256 hashes.
const CACHE_DOMAIN: &[u8] = b"vlie-wasm-cache-v1\0";

/// Envelope magic identifying a Vlie compiled-component cache file.
const MAGIC: &[u8; 8] = b"VLIECW01";

/// Fixed envelope header size: magic (8) + key digest (32) + payload SHA-256 (32) + length (8).
pub const HEADER_LEN: usize = 8 + 32 + 32 + 8;

/// Upper bound on a single cached `.cwasm` file read into memory.
/// A 1 MiB source component compiles to well under 64 MiB; capping reads keeps
/// corrupted or oversized files from exhausting host memory.
const MAX_CACHED_BYTES: usize = 64 * 1024 * 1024;

/// Disk cache of compiled WebAssembly components keyed by pack content hash,
/// `wasmtime` version, and engine configuration hash.
pub struct DiskCache {
    dir: PathBuf,
}

impl DiskCache {
    /// Create a disk cache rooted at `dir`.
    pub fn new(dir: PathBuf) -> Self {
        Self { dir }
    }

    /// Return the on-disk path for a pack's cache entry under the given engine.
    pub fn entry_path(&self, engine: &Engine, content_hash: &[u8; 32]) -> PathBuf {
        let config_hash = engine_config_hash(engine);
        let digest = self.entry_digest(&config_hash, content_hash);
        self.entry_path_for_digest(&digest)
    }

    /// Attempt to load and deserialize a compiled component from the cache.
    ///
    /// Returns `None` if the cache directory or entry is missing, unreadable,
    /// non-regular, not private to the current user, mismatched, truncated,
    /// tampered, or fails deserialization.
    pub(crate) fn load(
        &self,
        engine: &Engine,
        config_hash: &[u8; 32],
        content_hash: &[u8; 32],
    ) -> Option<Component> {
        let digest = self.entry_digest(config_hash, content_hash);
        let path = self.entry_path_for_digest(&digest);
        let bytes = read_private_regular_file(&self.dir, &path)?;
        let payload = parse_envelope(&path, &bytes, &digest)?;
        // SAFETY: `payload` comes from a no-follow opened regular file in the
        // private user cache directory (on Unix verified via `O_NOFOLLOW` +
        // `fstat` as owned by `geteuid()` with `mode & 0o022 == 0` inside an
        // owner-writable-only directory; on Windows opened with
        // `FILE_FLAG_OPEN_REPARSE_POINT` and verified non-reparse) whose
        // envelope magic, key digest, length, and SHA-256 all match the
        // current engine configuration and pinned pack hash.
        let deserialized = unsafe { Component::deserialize(engine, payload) };
        match deserialized {
            Ok(component) => Some(component),
            Err(error) => {
                tracing::debug!(
                    path = %path.display(),
                    error = %format_args!("{error:#}"),
                    "cached WebAssembly component failed to deserialize; recompiling"
                );
                None
            }
        }
    }

    /// Serialize `component` and atomically write it into the cache.
    ///
    /// Failures are logged and ignored so an unwritable or unsafe cache
    /// directory never prevents a valid pack from loading.
    pub(crate) fn store(
        &self,
        config_hash: &[u8; 32],
        content_hash: &[u8; 32],
        component: &Component,
    ) {
        let payload = match component.serialize() {
            Ok(bytes) => bytes,
            Err(error) => {
                tracing::warn!(
                    error = %format_args!("{error:#}"),
                    "failed to serialize WebAssembly component for disk cache"
                );
                return;
            }
        };
        let digest = self.entry_digest(config_hash, content_hash);
        let path = self.entry_path_for_digest(&digest);
        if let Err(error) = write_atomic(&self.dir, &path, &digest, &payload) {
            tracing::warn!(
                path = %path.display(),
                error = %error,
                "failed to write WebAssembly component disk cache entry"
            );
        }
    }

    fn entry_digest(&self, config_hash: &[u8; 32], content_hash: &[u8; 32]) -> [u8; 32] {
        let version = ModuleVersionStrategy::WasmtimeVersion.as_str();
        compute_entry_digest(content_hash, version, config_hash)
    }

    /// Path belonging to an already computed cache key.
    pub fn entry_path_for_digest(&self, digest: &[u8; 32]) -> PathBuf {
        let mut filename = String::with_capacity(64 + 6);
        for byte in digest {
            let _ = write!(&mut filename, "{byte:02x}");
        }
        filename.push_str(".cwasm");
        self.dir.join(filename)
    }
}

/// Compute a deterministic SHA-256 digest of the engine's compilation
/// compatibility environment (target triple, Cranelift/ISA flags, tunables,
/// features, and module version) together with all host-configured engine
/// settings.
pub fn engine_config_hash(engine: &Engine) -> [u8; 32] {
    let mut hasher = Sha256Hasher(Sha256::new());
    engine.precompile_compatibility_hash().hash(&mut hasher);
    engine.get_consume_fuel().hash(&mut hasher);
    engine.get_memory_init_cow().hash(&mut hasher);
    engine.get_epoch_interruption().hash(&mut hasher);
    engine
        .get_cranelift_nan_canonicalization()
        .hash(&mut hasher);
    engine.get_relaxed_simd_deterministic().hash(&mut hasher);
    engine.get_shared_memory().hash(&mut hasher);
    engine.get_concurrency_support().hash(&mut hasher);
    engine.get_max_wasm_stack().hash(&mut hasher);
    engine.get_wasm_backtrace_max_frames().hash(&mut hasher);
    engine.get_wasm_features().bits().hash(&mut hasher);
    hasher.finalize()
}

/// Bind the source digest, engine version, and complete configuration to one
/// deterministic cache key.
pub fn compute_entry_digest(
    content_hash: &[u8; 32],
    wasmtime_version: &str,
    config_hash: &[u8; 32],
) -> [u8; 32] {
    let mut hasher = Sha256::new();
    hasher.update(CACHE_DOMAIN);
    hasher.update(content_hash);
    let version_len = wasmtime_version.len() as u64;
    hasher.update(version_len.to_le_bytes());
    hasher.update(wasmtime_version.as_bytes());
    hasher.update(config_hash);
    hasher.finalize().into()
}

fn verify_private_cache_dir(dir: &Path) -> bool {
    let Ok(meta) = fs::symlink_metadata(dir) else {
        return false;
    };
    if !meta.file_type().is_dir() {
        tracing::debug!(
            path = %dir.display(),
            "ignoring non-directory or symlinked WebAssembly cache directory"
        );
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if meta.uid() != current_euid() || (meta.mode() & 0o022) != 0 {
            tracing::debug!(
                path = %dir.display(),
                mode = format_args!("{:o}", meta.mode() & 0o777),
                "ignoring WebAssembly cache directory writable by group or others"
            );
            return false;
        }
    }
    true
}

/// Read one bounded, private cache file without following its final link.
/// Returns `None` when the directory or file fails the admission checks.
pub fn read_private_regular_file(dir: &Path, path: &Path) -> Option<Vec<u8>> {
    if !verify_private_cache_dir(dir) {
        return None;
    }
    let link_meta = fs::symlink_metadata(path).ok()?;
    if !link_meta.file_type().is_file() {
        tracing::debug!(
            path = %path.display(),
            "ignoring non-regular WebAssembly cache entry"
        );
        return None;
    }
    let max_bytes = MAX_CACHED_BYTES as u64;
    if link_meta.len() > max_bytes {
        tracing::debug!(
            path = %path.display(),
            len = link_meta.len(),
            "ignoring oversized WebAssembly cache entry"
        );
        return None;
    }
    let (file, file_meta) = open_no_follow(path).ok()?;
    if !file_meta.is_file() {
        return None;
    }
    if file_meta.len() > max_bytes {
        tracing::debug!(
            path = %path.display(),
            len = file_meta.len(),
            "ignoring oversized WebAssembly cache entry"
        );
        return None;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if file_meta.uid() != current_euid() || (file_meta.mode() & 0o022) != 0 {
            tracing::debug!(
                path = %path.display(),
                mode = format_args!("{:o}", file_meta.mode() & 0o777),
                "ignoring WebAssembly cache entry writable by group or others"
            );
            return None;
        }
    }
    // The verified file length fits usize because it is at most 64 MiB.
    let capacity = file_meta.len() as usize;
    let mut bytes = Vec::with_capacity(capacity + 1);
    file.take(max_bytes + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    if bytes.len() > MAX_CACHED_BYTES {
        return None;
    }
    Some(bytes)
}

/// Open a cache entry without following a final link and read its metadata
/// from the opened descriptor. The caller still checks its regular-file type
/// and ownership. On Windows, opened reparse points are refused here.
///
/// # Errors
/// Returns the operating system error if the path cannot be opened or its
/// metadata cannot be read, or permission denied if it is a reparse point.
pub fn open_no_follow(path: &Path) -> io::Result<(fs::File, fs::Metadata)> {
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        // `O_NONBLOCK` prevents blocking if the path is swapped to a FIFO
        // between `symlink_metadata` and `open`.
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;
        const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000;
        // Opening a directory reparse point itself requires backup semantics.
        // Regular-file validation still happens at the cache reader boundary.
        options.custom_flags(FILE_FLAG_OPEN_REPARSE_POINT | FILE_FLAG_BACKUP_SEMANTICS);
    }
    let file = options.open(path)?;
    let metadata = file.metadata()?;
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0400;
        if metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
            tracing::debug!(
                path = %path.display(),
                "ignoring reparse-point WebAssembly cache entry"
            );
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "WebAssembly cache entry is a reparse point",
            ));
        }
    }
    Ok((file, metadata))
}

#[cfg(unix)]
fn current_euid() -> u32 {
    // SAFETY: `libc::geteuid` is an always-safe POSIX query with no preconditions.
    unsafe { libc::geteuid() }
}

fn parse_envelope<'a>(
    path: &Path,
    bytes: &'a [u8],
    expected_digest: &[u8; 32],
) -> Option<&'a [u8]> {
    if bytes.len() < HEADER_LEN {
        tracing::debug!(
            path = %path.display(),
            len = bytes.len(),
            "ignoring truncated WebAssembly cache envelope"
        );
        return None;
    }
    let (header, payload) = bytes.split_at(HEADER_LEN);
    if &header[0..8] != MAGIC {
        tracing::debug!(
            path = %path.display(),
            "ignoring WebAssembly cache entry with invalid magic"
        );
        return None;
    }
    if &header[8..40] != expected_digest {
        tracing::debug!(
            path = %path.display(),
            "ignoring WebAssembly cache entry with mismatched key digest"
        );
        return None;
    }
    let expected_payload_hash = &header[40..72];
    let mut len_bytes = [0; 8];
    len_bytes.copy_from_slice(&header[72..80]);
    let expected_len = u64::from_le_bytes(len_bytes);
    if payload.len() as u64 != expected_len {
        tracing::debug!(
            path = %path.display(),
            expected_len,
            actual_len = payload.len(),
            "ignoring WebAssembly cache entry with mismatched payload length"
        );
        return None;
    }
    let actual_payload_hash: [u8; 32] = Sha256::digest(payload).into();
    if actual_payload_hash.as_slice() != expected_payload_hash {
        tracing::debug!(
            path = %path.display(),
            "ignoring WebAssembly cache entry with mismatched payload checksum"
        );
        return None;
    }
    Some(payload)
}

/// Publish a key-bound cache envelope using a temporary file in the cache root.
///
/// # Errors
/// Returns an error when the envelope is too large, the directory is unsafe,
/// or writing and atomically replacing the destination fails.
pub fn write_atomic(
    dir: &Path,
    path: &Path,
    entry_digest: &[u8; 32],
    payload: &[u8],
) -> io::Result<()> {
    if payload.len() > MAX_CACHED_BYTES - HEADER_LEN {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "compiled WebAssembly component exceeds the cache entry size limit",
        ));
    }
    create_cache_dir(dir)?;
    if !verify_private_cache_dir(dir) {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "WebAssembly cache directory is not private to the current user",
        ));
    }
    let mut temporary = NamedTempFile::new_in(dir)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        temporary
            .as_file()
            .set_permissions(fs::Permissions::from_mode(0o600))?;
    }
    let payload_hash: [u8; 32] = Sha256::digest(payload).into();
    let payload_len = payload.len() as u64;
    temporary.write_all(MAGIC)?;
    temporary.write_all(entry_digest)?;
    temporary.write_all(&payload_hash)?;
    temporary.write_all(&payload_len.to_le_bytes())?;
    temporary.write_all(payload)?;
    temporary.flush()?;
    temporary.persist(path).map_err(|error| error.error)?;
    Ok(())
}

fn create_cache_dir(dir: &Path) -> io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(dir)
    }
    #[cfg(not(unix))]
    {
        fs::create_dir_all(dir)
    }
}

struct Sha256Hasher(Sha256);

impl Sha256Hasher {
    fn finalize(self) -> [u8; 32] {
        self.0.finalize().into()
    }
}

impl Hasher for Sha256Hasher {
    fn finish(&self) -> u64 {
        // Callers read the full 32-byte digest via `finalize()`.
        0
    }

    fn write(&mut self, bytes: &[u8]) {
        self.0.update(bytes);
    }
}
