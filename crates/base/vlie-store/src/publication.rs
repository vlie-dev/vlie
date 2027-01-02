// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Publish an LMDB extent before making its metadata visible.

use std::io;

use crate::StoreError;

/// The physical backing file whose extent a transaction publishes.
pub trait ExtentFile {
    /// Return the current length of the backing file in bytes.
    ///
    /// # Errors
    /// Returns an error when the length cannot be read.
    fn length(&self) -> io::Result<u64>;

    /// Set the physical length, without changing bytes inside the retained
    /// extent.
    ///
    /// # Errors
    /// Returns an error when the file cannot be resized.
    fn set_length(&self, length: u64) -> io::Result<()>;
}

impl ExtentFile for std::fs::File {
    fn length(&self) -> io::Result<u64> {
        Ok(self.metadata()?.len())
    }

    fn set_length(&self, length: u64) -> io::Result<()> {
        #[cfg(windows)]
        {
            let metadata = self.metadata()?;
            if length > metadata.len() {
                return extend_mapped_file(self, &metadata, length);
            }
        }
        self.set_len(length)
    }
}

/// Windows permits positional writes past the current end of a mapped file
/// (LMDB uses that mechanism), while SetEndOfFile can reject a live mapping.
/// Mark the file sparse on filesystems that support it, so reserving address
/// space does not allocate disk blocks for the unused tail.
#[cfg(windows)]
fn extend_mapped_file(
    file: &std::fs::File,
    metadata: &std::fs::Metadata,
    length: u64,
) -> io::Result<()> {
    use std::os::windows::fs::{FileExt, MetadataExt};
    use std::os::windows::io::AsRawHandle;
    use std::ptr::{null, null_mut};
    use windows_sys::Win32::Storage::FileSystem::FILE_ATTRIBUTE_SPARSE_FILE;
    use windows_sys::Win32::System::IO::DeviceIoControl;
    use windows_sys::Win32::System::Ioctl::FSCTL_SET_SPARSE;

    if metadata.file_attributes() & FILE_ATTRIBUTE_SPARSE_FILE == 0 {
        let mut returned = 0;
        // SAFETY: the live file handle is synchronous, the code takes no
        // input or output buffer, and `returned` lives through the call.
        unsafe {
            DeviceIoControl(
                file.as_raw_handle(),
                FSCTL_SET_SPARSE,
                null(),
                0,
                null_mut(),
                0,
                &mut returned,
                null_mut(),
            );
        }
    }
    if file.seek_write(&[0], length - 1)? != 1 {
        return Err(io::Error::from(io::ErrorKind::WriteZero));
    }
    Ok(())
}

/// Publish a transaction whose next committed extent is bounded by the map.
///
/// The caller holds the writer lock from before reading `committed` until
/// this function returns. `publish` commits the transaction and returns its
/// result and new committed extent. LMDB can count pages that a transaction
/// allocates and frees without writing them. Reserving the entire possible
/// extent before commit prevents a live reader from seeing a short file and
/// preserves committed data even if the writer dies. Only unused tail bytes
/// are trimmed afterwards. A commit failure or an interrupted trim can
/// leave an extra tail, which a later publication can safely trim.
///
/// # Errors
/// Returns a corruption error if the committed extent is already missing,
/// an I/O error if reservation fails, or the transaction's error if it
/// cannot commit. Failure to inspect or trim unused tail bytes is advisory
/// after the commit has succeeded.
pub fn publish_extent<R>(
    file: &(impl ExtentFile + ?Sized),
    committed: u64,
    map_size: u64,
    publish: impl FnOnce() -> Result<(R, u64), StoreError>,
) -> Result<R, StoreError> {
    let corrupt = || StoreError::Corrupt { table: "data.mdb" };
    let length = file.length()?;
    if length < committed || map_size < committed {
        return Err(corrupt());
    }
    if length < map_size {
        file.set_length(map_size)?;
    }
    let (result, end) = publish()?;
    if end < committed || end > map_size {
        return Err(corrupt());
    }
    match file.length() {
        Ok(length) if length < end => return Err(corrupt()),
        Ok(length) if length > end => {
            if let Err(error) = file.set_length(end) {
                tracing::debug!(%error, "could not trim unused store extent");
            }
        }
        Err(error) => tracing::debug!(%error, "could not check unused store extent"),
        Ok(_) => {}
    }
    Ok(result)
}
