// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Wire representations for external source coordinates and file identities.
//! SmolStr uses rkyv's smol_str-0_3 implementation (ArchivedString).

use rkyv::rancor::{Fallible, Source};
use rkyv::with::{ArchiveWith, DeserializeWith, SerializeWith};
use rkyv::{Archive, Archived, Place};
use text_size::{TextRange, TextSize};
use vlie_common::FileId;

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
coordinate!(FileId, u32, (), FileId::index, |v: &Archived<u32>| {
    FileId::new(v.to_native())
});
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
}
