// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The allocator hook a long-running process calls to give memory back.
//!
//! The binary owns the global allocator, so it registers how to purge it at
//! startup, and the language server calls [`purge`] after it drops memos,
//! without depending on the allocator (ADR-0871).

use std::sync::OnceLock;

static PURGE: OnceLock<fn()> = OnceLock::new();

/// Register `purge`, which returns the allocator's free pages to the
/// operating system. The first registration wins, because the process has
/// one global allocator.
pub fn set_purge(purge: fn()) {
    let _ = PURGE.set(purge);
}

/// Return the allocator's free pages to the operating system, or do nothing
/// when no purge is registered, as in a test binary on the system allocator.
pub fn purge() {
    if let Some(purge) = PURGE.get() {
        purge();
    }
}

/// Resident process memory in bytes where the platform exposes it.
pub use sys::{current_rss, peak_rss, physical_memory, private_rss};

mod sys {
    /// This process's peak resident memory in bytes.
    #[cfg(not(unix))]
    pub fn peak_rss() -> Option<u64> {
        None
    }

    /// This process's peak resident memory in bytes.
    #[cfg(unix)]
    pub fn peak_rss() -> Option<u64> {
        // SAFETY: `rusage` holds only integers, so all zeros is a value of it.
        // `getrusage` writes one `rusage` there and reads nothing else.
        let usage = unsafe {
            let mut usage: libc::rusage = std::mem::zeroed();
            if libc::getrusage(libc::RUSAGE_SELF, &mut usage) != 0 {
                return None;
            }
            usage
        };
        let max = u64::try_from(usage.ru_maxrss).ok()?;
        // macOS reports bytes, Linux kibibytes.
        if cfg!(target_os = "macos") {
            Some(max)
        } else {
            max.checked_mul(1024)
        }
    }

    /// This process's resident memory now, in bytes.
    #[cfg(target_os = "macos")]
    pub fn current_rss() -> Option<u64> {
        // SAFETY: `rusage_info_v0` holds only integers, so all zeros is a value
        // of it. `RUSAGE_INFO_V0` makes `proc_pid_rusage` write one value of
        // exactly that type there.
        unsafe {
            let mut info: libc::rusage_info_v0 = std::mem::zeroed();
            let rc = libc::proc_pid_rusage(
                libc::getpid(),
                libc::RUSAGE_INFO_V0,
                (&raw mut info).cast::<libc::rusage_info_t>(),
            );
            (rc == 0).then_some(info.ri_resident_size)
        }
    }

    /// This process's resident memory now, in bytes.
    #[cfg(target_os = "linux")]
    pub fn current_rss() -> Option<u64> {
        let statm = std::fs::read_to_string("/proc/self/statm").ok()?;
        let pages: u64 = statm.split_whitespace().nth(1)?.parse().ok()?;
        // SAFETY: `sysconf` reads a configuration value and has no preconditions.
        let page = unsafe { libc::sysconf(libc::_SC_PAGESIZE) };
        pages.checked_mul(u64::try_from(page).ok()?)
    }

    /// This process's resident memory now, in bytes.
    #[cfg(windows)]
    pub fn current_rss() -> Option<u64> {
        use windows_sys::Win32::System::ProcessStatus::{
            GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS,
        };
        use windows_sys::Win32::System::Threading::GetCurrentProcess;

        let size = u32::try_from(std::mem::size_of::<PROCESS_MEMORY_COUNTERS>()).ok()?;
        // SAFETY: the counter struct holds only integers, so all zeros is a
        // value of it. It is writable for exactly `size` bytes, and the
        // pseudo-handle GetCurrentProcess returns is valid for this process.
        unsafe {
            let mut counters: PROCESS_MEMORY_COUNTERS = std::mem::zeroed();
            counters.cb = size;
            (GetProcessMemoryInfo(GetCurrentProcess(), &mut counters, size) != 0)
                .then_some(counters.WorkingSetSize as u64)
        }
    }

    /// This process's resident memory now, in bytes.
    #[cfg(not(any(target_os = "macos", target_os = "linux", windows)))]
    pub fn current_rss() -> Option<u64> {
        None
    }

    /// The machine's physical memory in bytes.
    #[cfg(unix)]
    pub fn physical_memory() -> Option<u64> {
        // SAFETY: `sysconf` reads a configuration value and has no preconditions.
        let (pages, page) = unsafe {
            (
                libc::sysconf(libc::_SC_PHYS_PAGES),
                libc::sysconf(libc::_SC_PAGESIZE),
            )
        };
        u64::try_from(pages)
            .ok()?
            .checked_mul(u64::try_from(page).ok()?)
    }

    /// The machine's physical memory in bytes.
    #[cfg(windows)]
    pub fn physical_memory() -> Option<u64> {
        use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};

        let size = u32::try_from(std::mem::size_of::<MEMORYSTATUSEX>()).ok()?;
        // SAFETY: the status struct holds only integers, so all zeros is a
        // value of it. It is writable and `dwLength` names its size, as the
        // call requires.
        unsafe {
            let mut status: MEMORYSTATUSEX = std::mem::zeroed();
            status.dwLength = size;
            (GlobalMemoryStatusEx(&mut status) != 0).then_some(status.ullTotalPhys)
        }
    }

    /// The machine's physical memory in bytes.
    #[cfg(not(any(unix, windows)))]
    pub fn physical_memory() -> Option<u64> {
        None
    }

    /// The memory this process alone holds now, in bytes: its resident
    /// memory less the file-backed pages, such as a memory-mapped store's,
    /// which the kernel can drop and read back from the file.
    #[cfg(target_os = "macos")]
    pub fn private_rss() -> Option<u64> {
        // SAFETY: `rusage_info_v0` holds only integers, so all zeros is a value
        // of it. `RUSAGE_INFO_V0` makes `proc_pid_rusage` write one value of
        // exactly that type there.
        unsafe {
            let mut info: libc::rusage_info_v0 = std::mem::zeroed();
            let rc = libc::proc_pid_rusage(
                libc::getpid(),
                libc::RUSAGE_INFO_V0,
                (&raw mut info).cast::<libc::rusage_info_t>(),
            );
            (rc == 0).then_some(info.ri_phys_footprint)
        }
    }

    /// The memory this process alone holds now, in bytes: its resident
    /// memory less the file-backed pages, such as a memory-mapped store's,
    /// which the kernel can drop and read back from the file.
    #[cfg(target_os = "linux")]
    pub fn private_rss() -> Option<u64> {
        let statm = std::fs::read_to_string("/proc/self/statm").ok()?;
        let mut fields = statm.split_whitespace().skip(1);
        let resident: u64 = fields.next()?.parse().ok()?;
        let shared: u64 = fields.next()?.parse().ok()?;
        // SAFETY: `sysconf` reads a configuration value and has no preconditions.
        let page = unsafe { libc::sysconf(libc::_SC_PAGESIZE) };
        resident
            .saturating_sub(shared)
            .checked_mul(u64::try_from(page).ok()?)
    }

    /// The memory this process alone holds now, in bytes.
    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    pub fn private_rss() -> Option<u64> {
        None
    }
}

#[cfg(test)]
mod tests {
    /// File-backed pages a process maps and reads count toward its resident
    /// memory but not toward its private memory.
    #[cfg(target_os = "linux")]
    #[test]
    fn mapped_file_pages_are_not_private() {
        use std::io::Write;
        let mut file = tempfile::tempfile().unwrap();
        file.write_all(&vec![1u8; 64 << 20]).unwrap();
        let (Some(rss), Some(private)) = (super::current_rss(), super::private_rss()) else {
            return;
        };
        // SAFETY: the mapping is private to this test, read-only and
        // unmapped before the file closes.
        let total = unsafe {
            let length = 64 << 20;
            let map = libc::mmap(
                std::ptr::null_mut(),
                length,
                libc::PROT_READ,
                libc::MAP_SHARED,
                std::os::fd::AsRawFd::as_raw_fd(&file),
                0,
            );
            assert_ne!(map, libc::MAP_FAILED);
            let bytes = std::slice::from_raw_parts(map.cast::<u8>(), length);
            let total: u64 = bytes.iter().step_by(4096).map(|&b| u64::from(b)).sum();
            let grown = super::current_rss().unwrap() - rss;
            let private_grown = super::private_rss().unwrap().saturating_sub(private);
            libc::munmap(map, length);
            assert!(grown >= 48 << 20, "resident grew by {grown}");
            assert!(private_grown < 16 << 20, "private grew by {private_grown}");
            total
        };
        assert_eq!(total, 16384);
    }
}
