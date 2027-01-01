// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Positional reads bound to an archive's content identity.

use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::ops::Range;

use vlie_core::ContentHash;
use xxhash_rust::xxh3::Xxh3;

/// Hash an archive in independently verifiable blocks if its status stamp
/// cannot certify the bytes. Keep the witness bounded even for large files.
pub(crate) const IO_CHUNK_BYTES: usize = 64 << 10;
const MAX_BLOCK_HASHES: u64 = 1 << 20;

/// The block hashes come from the same stream as the archive identity.
/// Reading a range checks every block intersecting it and copies the requested
/// bytes from those very reads, so a write cannot race between verification
/// and returning the resource.
#[derive(Debug)]
pub(crate) struct BlockDigests {
    start: u64,
    block_bytes: u64,
    file_len: u64,
    hashes: Vec<ContentHash>,
}

impl BlockDigests {
    pub(crate) fn capture(
        file: &File,
        file_len: u64,
        range: Range<u64>,
    ) -> io::Result<(ContentHash, Self)> {
        if range.start > range.end || range.end > file_len {
            return Err(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                "archive length changed",
            ));
        }
        let start = range.start;
        let length = file_len - start;
        let block_bytes = length.div_ceil(MAX_BLOCK_HASHES).max(IO_CHUNK_BYTES as u64);
        let mut hashes = Vec::with_capacity(length.div_ceil(block_bytes) as usize);
        let mut buffer = vec![0; IO_CHUNK_BYTES];
        let mut whole = Xxh3::new();
        let mut offset = start;
        while offset < file_len {
            let end = offset.saturating_add(block_bytes).min(file_len);
            let mut block = Xxh3::new();
            while offset < end {
                vlie_runtime::cancellation::checkpoint();
                let size = (end - offset).min(IO_CHUNK_BYTES as u64) as usize;
                let chunk = &mut buffer[..size];
                read_resource(file, offset, chunk)?;
                block.update(chunk);
                // Include the ZIP footer in the block checks without
                // including it in the central-directory identity.
                let hashed = range.end.saturating_sub(offset).min(size as u64) as usize;
                whole.update(&chunk[..hashed]);
                offset += size as u64;
            }
            hashes.push(ContentHash::from_xxh3_128(block.digest128()));
        }
        Ok((
            ContentHash::from_xxh3_128(whole.digest128()),
            Self {
                start,
                block_bytes,
                file_len,
                hashes,
            },
        ))
    }

    pub(crate) fn read(&self, file: &File, start: u64, bytes: &mut [u8]) -> io::Result<()> {
        let end = start
            .checked_add(bytes.len() as u64)
            .filter(|&end| start >= self.start && end <= self.file_len)
            .ok_or_else(|| io::Error::from(io::ErrorKind::UnexpectedEof))?;
        if bytes.is_empty() {
            return Ok(());
        }
        let mut buffer = vec![0; IO_CHUNK_BYTES];
        for block_index in
            (start - self.start) / self.block_bytes..=(end - 1 - self.start) / self.block_bytes
        {
            let mut offset = self.start + block_index * self.block_bytes;
            let block_end = offset.saturating_add(self.block_bytes).min(self.file_len);
            let mut block = Xxh3::new();
            while offset < block_end {
                vlie_runtime::cancellation::checkpoint();
                let size = (block_end - offset).min(IO_CHUNK_BYTES as u64) as usize;
                let chunk = &mut buffer[..size];
                read_resource(file, offset, chunk)?;
                block.update(chunk);
                let next = offset + size as u64;
                let overlap_start = start.max(offset);
                let overlap_end = end.min(next);
                if overlap_start < overlap_end {
                    bytes[(overlap_start - start) as usize..(overlap_end - start) as usize]
                        .copy_from_slice(
                            &chunk[(overlap_start - offset) as usize
                                ..(overlap_end - offset) as usize],
                        );
                }
                offset = next;
            }
            if self.hashes.get(block_index as usize)
                != Some(&ContentHash::from_xxh3_128(block.digest128()))
            {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "archive changed during a verified read",
                ));
            }
        }
        Ok(())
    }
}

/// Positional resource reads keep the index's original open file and do
/// not share a seek cursor with readers of other classes.
#[cfg(unix)]
pub(crate) fn read_resource(file: &File, offset: u64, bytes: &mut [u8]) -> std::io::Result<()> {
    use std::os::unix::fs::FileExt;
    file.read_exact_at(bytes, offset)
}

#[cfg(windows)]
pub(crate) fn read_resource(
    file: &File,
    mut offset: u64,
    mut bytes: &mut [u8],
) -> std::io::Result<()> {
    use std::os::windows::fs::FileExt;
    while !bytes.is_empty() {
        let read = file.seek_read(bytes, offset)?;
        if read == 0 {
            return Err(std::io::ErrorKind::UnexpectedEof.into());
        }
        offset += read as u64;
        bytes = &mut bytes[read..];
    }
    Ok(())
}

/// A fixed-length view of the opened ZIP. The directory and end records
/// are always checked. ZIP64 covers the local data too. Ordinary entries
/// have a CRC in the verified directory, checked by the ZIP decoder.
pub struct VerifiedFile {
    file: File,
    blocks: BlockDigests,
    position: u64,
}

impl VerifiedFile {
    pub(crate) fn capture(mut file: File) -> io::Result<(Self, ContentHash, Option<u64>)> {
        let file_len = file.metadata()?.len();
        let range = ContentHash::archive_byte_range(&mut file)?;
        let directory = (range.end < file_len).then_some(range.start);
        let (hash, blocks) = BlockDigests::capture(&file, file_len, range.clone())?;
        let mut reader = Self {
            file,
            blocks,
            position: 0,
        };
        // A concurrent write between locating and hashing the directory
        // must not change which bytes the verified end record identifies.
        if ContentHash::archive_byte_range(&mut reader)? != range {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "ZIP directory moved during capture",
            ));
        }
        Ok((reader, hash, directory))
    }
}

impl Read for VerifiedFile {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let size = self
            .blocks
            .file_len
            .saturating_sub(self.position)
            .min(buf.len() as u64) as usize;
        if size == 0 {
            return Ok(0);
        }
        let plain = self
            .blocks
            .start
            .saturating_sub(self.position)
            .min(size as u64) as usize;
        if plain > 0 {
            read_resource(&self.file, self.position, &mut buf[..plain])?;
        }
        if plain < size {
            self.blocks.read(
                &self.file,
                self.position + plain as u64,
                &mut buf[plain..size],
            )?;
        }
        self.position += size as u64;
        Ok(size)
    }
}

impl Seek for VerifiedFile {
    fn seek(&mut self, from: SeekFrom) -> io::Result<u64> {
        self.position = match from {
            SeekFrom::Start(offset) => Some(offset),
            SeekFrom::Current(delta) => self.position.checked_add_signed(delta),
            SeekFrom::End(delta) => self.blocks.file_len.checked_add_signed(delta),
        }
        .ok_or_else(|| io::Error::from(io::ErrorKind::InvalidInput))?;
        Ok(self.position)
    }
}
