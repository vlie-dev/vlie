// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Guard mapped reads against concurrent file truncation and I/O failures.
//!
//! LMDB reads values, B-tree pages and its own metadata straight from the
//! map, so a data file truncated or failing I/O underneath a live process
//! raises `SIGBUS` on whatever instruction touches a lost page. On Unix every
//! transaction runs inside [`guarded`]. Two recovery paths cooperate:
//!
//! - [`readable`] (`vlie_probe`) and [`try_read`] (`vlie_fault_try`) install a
//!   thread-local `sigsetjmp` target. A mapping fault (`SIGBUS` or an address
//!   or protection `SIGSEGV`) jumps back to C without substituting a zero
//!   page. `try_read` jumps over its Rust trampoline, closure, and heed/LMDB
//!   read call. Callers must ensure the
//!   wrapped operation acquires no locks, performs no heap allocations, and
//!   holds no active values with non-trivial `Drop` glue across the jump.
//! - Outside a `sigsetjmp` target (such as opening a read transaction or a
//!   write transaction), only `SIGBUS` substitutes an anonymous zero page
//!   and records the fault so the surrounding [`guarded`] region discards
//!   the result without jumping over locks or destructors.

/// A copy of the range protected by the store's resize gate.
#[derive(Copy, Clone, Default)]
#[repr(C)]
pub(super) struct Mapping {
    base: usize,
    len: usize,
}

impl crate::Store {
    /// Ask the kernel to release clean pages from an idle index. A busy
    /// store keeps its pages so reclamation never waits on the writer.
    pub fn release_pages(&self) {
        #[cfg(unix)]
        if let Some(map) = self.gate.try_write()
            && map.len != 0
            && !self.is_corrupt()
        {
            // SAFETY: the exclusive gate pins the read-only, file-backed
            // data mapping. LMDB writes through the file descriptor. Dropping
            // page table entries leaves the committed bytes unchanged.
            unsafe {
                libc::madvise(map.base as *mut libc::c_void, map.len, libc::MADV_DONTNEED);
            }
        }
    }
}

/// The outcome of a region that absorbed a mapping fault.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(super) struct Faulted;

#[cfg(unix)]
unsafe extern "C" {
    fn vlie_fault_install() -> std::ffi::c_int;
    fn vlie_map_base(fd: std::ffi::c_int, len: usize) -> usize;
    fn vlie_fault_enter(map: Mapping) -> Mapping;
    fn vlie_fault_leave(outer: Mapping) -> std::ffi::c_int;
    fn vlie_fault_seen() -> std::ffi::c_int;
    fn vlie_probe(bytes: *const u8, len: usize) -> std::ffi::c_int;
    fn vlie_fault_try(
        f: unsafe extern "C" fn(*mut std::ffi::c_void),
        ctx: *mut std::ffi::c_void,
    ) -> std::ffi::c_int;
}

/// Install the process's fault handler.
///
/// # Errors
///
/// Returns `Err` when the operating system refuses the handler, so the store
/// is never opened without the protection its reads rely on.
#[cfg(unix)]
pub(super) fn install() -> std::io::Result<()> {
    // SAFETY: installation runs once per process under `pthread_once` and
    // chains unrelated faults to each signal's previous disposition.
    if unsafe { vlie_fault_install() } != 0 {
        Ok(())
    } else {
        Err(std::io::Error::other(
            "cannot install the store's mapping fault handlers",
        ))
    }
}

#[cfg(not(unix))]
pub(super) fn install() -> std::io::Result<()> {
    Ok(())
}

/// One thread's stay in a guarded region. Dropping it, as unwinding does,
/// leaves the region, so the thread's depth stays balanced.
#[cfg(unix)]
struct Region(Mapping);

#[cfg(unix)]
impl Region {
    fn enter(map: Mapping) -> Self {
        // SAFETY: the gate keeps this mapping stable until the region ends.
        Self(unsafe { vlie_fault_enter(map) })
    }

    /// Leave the region, reporting whether it absorbed a fault.
    fn leave(self) -> bool {
        let outer = std::mem::ManuallyDrop::new(self).0;
        // SAFETY: restore the thread's range saved by Region::enter.
        unsafe { vlie_fault_leave(outer) != 0 }
    }
}

#[cfg(unix)]
impl Drop for Region {
    fn drop(&mut self) {
        // SAFETY: as in `Region::leave`.
        unsafe { vlie_fault_leave(self.0) };
    }
}

/// Run `f` with mapping faults on this thread absorbed, and report whether
/// any occurred while it ran.
#[cfg(unix)]
pub(super) fn guarded<R>(map: Mapping, f: impl FnOnce() -> R) -> Result<R, Faulted> {
    let region = Region::enter(map);
    let result = f();
    if region.leave() {
        return Err(Faulted);
    }
    Ok(result)
}

#[cfg(not(unix))]
pub(super) fn guarded<R>(_: Mapping, f: impl FnOnce() -> R) -> Result<R, Faulted> {
    Ok(f())
}

/// Run a pure read-only operation (no locks, no heap allocations, no
/// destructors that must run on jump) inside the active guarded region so a
/// mapping fault jumps out of C instead of resuming LMDB on a zeroed page.
///
/// # Safety
///
/// `f` must not acquire locks, allocate resources that would leak, or hold
/// active values with non-trivial `Drop` implementations across a `siglongjmp`.
#[cfg(unix)]
pub(super) unsafe fn try_read<F: FnOnce() -> R, R>(f: F) -> Result<R, Faulted> {
    struct State<F, R> {
        f: Option<F>,
        out: Option<R>,
    }

    unsafe extern "C" fn trampoline<F: FnOnce() -> R, R>(ctx: *mut std::ffi::c_void) {
        // SAFETY: `ctx` points to the live `State` on `try_read`'s stack frame.
        let state = unsafe { &mut *ctx.cast::<State<F, R>>() };
        if let Some(f) = state.f.take() {
            state.out = Some(f());
        }
    }

    let mut state = State {
        f: Some(f),
        out: None,
    };
    // SAFETY: caller upholds that a mapping fault can abort `f` by `siglongjmp`.
    let ok = unsafe {
        vlie_fault_try(
            trampoline::<F, R>,
            std::ptr::from_mut(&mut state).cast::<std::ffi::c_void>(),
        )
    };
    if ok != 0
        && let Some(value) = state.out
    {
        Ok(value)
    } else {
        Err(Faulted)
    }
}

/// Run a pure read-only operation without Unix signal handling.
///
/// # Safety
///
/// Same contract as the Unix implementation.
#[cfg(not(unix))]
pub(super) unsafe fn try_read<F: FnOnce() -> R, R>(f: F) -> Result<R, Faulted> {
    Ok(f())
}

/// Probe each page of the mapped frame before checksumming it.
pub(super) fn readable(bytes: &[u8]) -> bool {
    #[cfg(unix)]
    // SAFETY: the active transaction pins this slice for the entire C call.
    unsafe {
        vlie_probe(bytes.as_ptr(), bytes.len()) != 0
    }
    #[cfg(not(unix))]
    {
        let _ = bytes;
        true
    }
}

/// Whether the current region has absorbed a fault so far, so a write
/// transaction aborts instead of committing pages it built from zeros.
#[cfg(unix)]
pub(super) fn faulted() -> bool {
    // SAFETY: reads this thread's fault record.
    unsafe { vlie_fault_seen() != 0 }
}

#[cfg(not(unix))]
pub(super) fn faulted() -> bool {
    false
}

/// The probe's view of the committed extent: the data file must hold every
/// page the latest commit names. A file cut inside a page reads as zeros
/// instead of faulting, so this length check is the only signal for it.
///
/// LMDB counts a page that one transaction takes and frees again, and never
/// writes it, so a commit alone can leave the file short of its own extent.
/// The writer reserves the full possible extent before it publishes a
/// commit, then trims the unused tail under the writer lock.
pub(super) struct Guard {
    file: std::fs::File,
    page_size: usize,
}

impl Guard {
    pub(super) fn new(
        dir: &std::path::Path,
        env: &crate::Env,
        writable: bool,
    ) -> std::io::Result<Self> {
        install()?;
        let file = std::fs::File::options()
            .read(true)
            .write(writable)
            .open(dir.join("data.mdb"))?;
        Ok(Self {
            file,
            page_size: env.unnamed_database_stat().page_size as usize,
        })
    }

    /// Resolve the mapping after LMDB opens or remaps it, under exclusive access.
    pub(super) fn mapping(&self, env: &crate::Env) -> Mapping {
        #[cfg(unix)]
        {
            use std::os::fd::AsRawFd;
            let len = env.info().map_size;
            // SAFETY: the file stays open and the routine only inspects the
            // process's mapping table. No pointer is retained by C.
            let base = unsafe { vlie_map_base(self.file.as_raw_fd(), len) };
            if base != 0 {
                return Mapping { base, len };
            }
        }
        #[cfg(not(unix))]
        let _ = env;
        Mapping::default()
    }

    /// The length of the data file, zero when it can't be told.
    pub(super) fn length(&self) -> u64 {
        self.file.metadata().map_or(0, |metadata| metadata.len())
    }

    /// Where the last page of the latest commit ends, or `None` when the
    /// commit itself is lost. Call it inside a [`guarded`] region, because the
    /// page number is read from the map.
    fn extent(&self, env: &crate::Env) -> Option<u64> {
        if self.length() < (2 * self.page_size) as u64 {
            return None;
        }
        self.committed_extent(env)
    }

    /// Read the committed extent from metadata while the mapped metapages
    /// are known to be present, inside a guarded region.
    pub(super) fn committed_extent(&self, env: &crate::Env) -> Option<u64> {
        // SAFETY: `mdb_env_info` only reads the meta page with no locks or allocations.
        let info = unsafe { try_read(|| env.info()) }.ok()?;
        let end = info
            .last_page_number
            .checked_add(1)?
            .checked_mul(self.page_size)?;
        u64::try_from(end).ok()
    }

    /// Whether the file still holds the latest commit. Call it inside a
    /// [`guarded`] region.
    pub(super) fn extent_intact(&self, env: &crate::Env) -> bool {
        // Sample the length *after* reading the commit, so concurrent growth
        // can't make a valid commit look truncated.
        self.extent(env).is_some_and(|end| self.length() >= end)
    }

    /// Reserve the map's possible extent before publishing a transaction.
    /// The caller holds the writer lock and has checked the old extent.
    pub(super) fn publish<R>(
        &self,
        env: &crate::Env,
        commit: impl FnOnce() -> Result<R, crate::StoreError>,
    ) -> Result<R, crate::StoreError> {
        let corrupt = || crate::StoreError::Corrupt { table: "data.mdb" };
        let committed = self.extent(env).ok_or_else(corrupt)?;
        // SAFETY: the surrounding guarded region pins the mapping and
        // mdb_env_info reads the committed meta page without allocating.
        let info = unsafe { try_read(|| env.info()) }.map_err(|_| corrupt())?;
        let map_size = u64::try_from(info.map_size).map_err(|_| corrupt())?;
        crate::publish_extent(&self.file, committed, map_size, || {
            let result = commit()?;
            Ok((result, self.committed_extent(env).ok_or_else(corrupt)?))
        })
    }
}
