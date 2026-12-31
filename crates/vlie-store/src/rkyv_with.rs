// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Wire representations for external source coordinates and file identities.
//! SmolStr uses rkyv's smol_str-0_3 implementation (ArchivedString).

use rkyv::rancor::{Fallible, Source};
use rkyv::with::{ArchiveWith, DeserializeWith, SerializeWith};
use rkyv::{Archive, Archived, Place};
use text_size::{TextRange, TextSize};
use vlie_common::FileId;

/// Checked persisted file identifier in the valid non-reserved namespace.
#[derive(Archive)]
#[rkyv(bytecheck(verify))]
pub struct StoredFileId(u32);

// SAFETY: The field is a valid u32. Checking that the identifier lies outside
// the reserved high-bit range is the only further invariant.
unsafe impl<C: Fallible + ?Sized> rkyv::bytecheck::Verify<C> for ArchivedStoredFileId
where
    C::Error: Source,
{
    fn verify(&self, _: &mut C) -> Result<(), C::Error> {
        let id = FileId::new(self.0.to_native());
        if !id.is_valid() {
            rkyv::rancor::fail!(std::io::Error::other("invalid or reserved file id"));
        }
        Ok(())
    }
}

impl From<&ArchivedStoredFileId> for FileId {
    fn from(id: &ArchivedStoredFileId) -> Self {
        Self::new(id.0.to_native())
    }
}

/// Checked half-open byte range.
#[derive(Archive)]
#[rkyv(bytecheck(verify))]
pub struct Range(u32, u32);

// SAFETY: Both fields are valid u32s. Ordering is the only further invariant.
unsafe impl<C: Fallible + ?Sized> rkyv::bytecheck::Verify<C> for ArchivedRange
where
    C::Error: Source,
{
    fn verify(&self, _: &mut C) -> Result<(), C::Error> {
        if self.0 > self.1 {
            rkyv::rancor::fail!(std::io::Error::other("reversed text range"));
        }
        Ok(())
    }
}

impl From<&ArchivedRange> for TextRange {
    fn from(range: &ArchivedRange) -> Self {
        Self::new(range.0.to_native().into(), range.1.to_native().into())
    }
}

/// Stores a source coordinate or file identity as fixed-width integers.
pub struct Coordinate;

macro_rules! coordinate {
    ($native:ty, $wire:ty, $resolver:expr, $encode:expr, $decode:expr) => {
        impl ArchiveWith<$native> for Coordinate {
            type Archived = Archived<$wire>;
            type Resolver = ();
            fn resolve_with(value: &$native, (): (), out: Place<Self::Archived>) {
                let wire: $wire = ($encode)(*value);
                wire.resolve($resolver, out);
            }
        }
        impl<S: Fallible + ?Sized> SerializeWith<$native, S> for Coordinate {
            fn serialize_with(_: &$native, _: &mut S) -> Result<(), S::Error> {
                Ok(())
            }
        }
        impl<D: Fallible + ?Sized> DeserializeWith<Archived<$wire>, $native, D> for Coordinate {
            fn deserialize_with(value: &Archived<$wire>, _: &mut D) -> Result<$native, D::Error> {
                Ok(($decode)(value))
            }
        }
    };
}
coordinate!(
    FileId,
    StoredFileId,
    StoredFileIdResolver(()),
    |id: FileId| StoredFileId(id.index()),
    FileId::from
);
coordinate!(TextSize, u32, (), u32::from, |v: &Archived<u32>| {
    TextSize::new(v.to_native())
});
coordinate!(
    TextRange,
    Range,
    RangeResolver((), ()),
    |r: TextRange| Range(r.start().into(), r.end().into()),
    TextRange::from
);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_reversed_ranges() {
        let bytes = [2, 0, 0, 0, 1, 0, 0, 0];
        assert!(rkyv::access::<ArchivedRange, rkyv::rancor::Error>(&bytes).is_err());
    }

    #[test]
    fn rejects_invalid_and_reserved_file_ids() {
        for raw in [0u32, 42, FileId::MAX_INDEX] {
            let bytes = raw.to_le_bytes();
            let archived =
                rkyv::access::<ArchivedStoredFileId, rkyv::rancor::Error>(&bytes).expect("valid");
            assert_eq!(FileId::from(archived), FileId::new(raw));
        }
        for raw in [FileId::RESERVED_BIT, FileId::RESERVED_BIT | 1, u32::MAX] {
            let bytes = raw.to_le_bytes();
            assert!(
                rkyv::access::<ArchivedStoredFileId, rkyv::rancor::Error>(&bytes).is_err(),
                "expected reserved/invalid file id {raw:#x} to be rejected"
            );
        }
    }
}
