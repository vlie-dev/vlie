// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Takes pages of a live store's mapping away, as failing storage does. The
//! data file keeps its length, so the store can't tell by that.

use std::os::fd::AsRawFd as _;
use std::os::unix::fs::MetadataExt as _;
use std::path::{Path, PathBuf};

use super::page_size;

/// How a page is taken away.
#[derive(Copy, Clone, Debug)]
pub(crate) enum Loss {
    /// The mapping denies access, which raises `SIGSEGV`.
    Denied,
    /// No file data is behind the page, which raises `SIGBUS`.
    Unbacked,
}

/// The mapping of one data file in this process.
pub(crate) struct Mapping {
    data: PathBuf,
    base: usize,
    len: usize,
    empty: std::fs::File,
}

/// One region of this process's address space.
struct Region {
    start: usize,
    end: usize,
    access: String,
    inode: u64,
}

fn regions() -> Vec<Region> {
    let maps = std::fs::read_to_string("/proc/self/maps").unwrap();
    maps.lines()
        .map(|line| {
            let fields: Vec<_> = line.split_ascii_whitespace().collect();
            let (start, end) = fields[0].split_once('-').unwrap();
            Region {
                start: usize::from_str_radix(start, 16).unwrap(),
                end: usize::from_str_radix(end, 16).unwrap(),
                access: fields[1].to_owned(),
                inode: fields[4].parse().unwrap(),
            }
        })
        .collect()
}

impl Mapping {
    /// The mapping of the data file in the format directory `path`.
    pub(crate) fn of(path: &Path) -> Self {
        let data = path.join("data.mdb");
        let inode = std::fs::metadata(&data).unwrap().ino();
        let mut mapped = regions();
        mapped.retain(|region| region.inode == inode && region.access == "r--s");
        // A page put back stays a region of its own beside the others.
        let whole = mapped.windows(2).all(|pair| pair[0].end == pair[1].start);
        assert!(whole && !mapped.is_empty(), "the data file is mapped once");
        let (start, end) = (mapped[0].start, mapped[mapped.len() - 1].end);
        Self {
            data,
            base: start,
            len: end - start,
            empty: tempfile::tempfile().unwrap(),
        }
    }

    /// Whether the lost `page` is still what [`Mapping::lose`] made of it,
    /// rather than a page of zeros the fault handler put there.
    pub(crate) fn still_lost(&self, page: usize, loss: Loss) -> bool {
        let address = self.address(page) as usize;
        let file = match loss {
            Loss::Denied => std::fs::metadata(&self.data),
            Loss::Unbacked => self.empty.metadata(),
        };
        let inode = file.unwrap().ino();
        regions()
            .iter()
            .any(|region| (region.start..region.end).contains(&address) && region.inode == inode)
    }

    /// How many pages the data file has.
    pub(crate) fn pages(&self) -> usize {
        usize::try_from(std::fs::metadata(&self.data).unwrap().len()).unwrap() / page_size()
    }

    fn address(&self, page: usize) -> *mut libc::c_void {
        let offset = page * page_size();
        assert!(offset < self.len);
        (self.base + offset) as *mut libc::c_void
    }

    fn protect(&self, page: usize, access: libc::c_int) {
        // SAFETY: the page belongs to the data file's read-only mapping, and
        // the store's fault handler answers every read of it.
        let done = unsafe { libc::mprotect(self.address(page), page_size(), access) };
        assert_eq!(done, 0, "{}", std::io::Error::last_os_error());
    }

    fn map(&self, page: usize, file: &std::fs::File, offset: usize) {
        // SAFETY: replaces one page of the data file's read-only mapping by a
        // page with the same access. No reference into the page is live.
        let mapped = unsafe {
            libc::mmap(
                self.address(page),
                page_size(),
                libc::PROT_READ,
                libc::MAP_SHARED | libc::MAP_FIXED,
                file.as_raw_fd(),
                libc::off_t::try_from(offset).unwrap(),
            )
        };
        assert_eq!(
            mapped,
            self.address(page),
            "{}",
            std::io::Error::last_os_error()
        );
    }

    /// Take `page` away.
    pub(crate) fn lose(&self, page: usize, loss: Loss) {
        match loss {
            Loss::Denied => self.protect(page, libc::PROT_NONE),
            Loss::Unbacked => self.map(page, &self.empty, 0),
        }
    }

    /// Put `page` of the data file back.
    pub(crate) fn restore(&self, page: usize, loss: Loss) {
        match loss {
            Loss::Denied => self.protect(page, libc::PROT_READ),
            Loss::Unbacked => {
                let data = std::fs::File::open(&self.data).unwrap();
                self.map(page, &data, page * page_size());
            }
        }
    }
}
