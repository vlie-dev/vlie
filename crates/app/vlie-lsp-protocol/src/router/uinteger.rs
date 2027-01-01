// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The range of LSP's `uinteger`, which ends at 2^31 - 1.
//!
//! The protocol types hold one in a `u32`, so a decoded message can carry a number no LSP peer may
//! send. Serializing the decoded parameters into [`Range`] visits exactly the fields the protocol
//! types as `uinteger`, and leaves out the numbers in a field that takes any JSON.

use std::fmt;

use serde::Serialize;
use serde::ser::{self, Serializer};

/// The largest `uinteger`.
const MAX: u32 = i32::MAX.unsigned_abs();

/// A `uinteger` past the range, or a value that can't be visited.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct OutOfRange(String);

impl ser::Error for OutOfRange {
    fn custom<T: fmt::Display>(message: T) -> Self {
        Self(message.to_string())
    }
}

/// Checks every `uinteger` in `params`.
///
/// # Errors
/// Returns an error when a `uinteger` exceeds its range or cannot be visited.
pub fn check(params: &impl Serialize) -> Result<(), OutOfRange> {
    params.serialize(Range)
}

/// A serializer that writes nothing and refuses a `uinteger` past [`MAX`].
#[derive(Copy, Clone)]
struct Range;

/// Accepts a scalar that is no `uinteger`.
macro_rules! accept {
    ($($method:ident: $type:ty),* $(,)?) => {
        $(fn $method(self, _: $type) -> Result<(), OutOfRange> {
            Ok(())
        })*
    };
}

/// Visits the parts of a compound value.
macro_rules! visit {
    ($($part:ident: $method:ident($($name:ty)?)),* $(,)?) => {
        $(impl ser::$part for Range {
            type Ok = ();
            type Error = OutOfRange;

            fn $method<T: Serialize + ?Sized>(
                &mut self,
                $(_: $name,)?
                value: &T,
            ) -> Result<(), OutOfRange> {
                value.serialize(*self)
            }

            fn end(self) -> Result<(), OutOfRange> {
                Ok(())
            }
        })*
    };
}

visit! {
    SerializeSeq: serialize_element(),
    SerializeTuple: serialize_element(),
    SerializeTupleStruct: serialize_field(),
    SerializeTupleVariant: serialize_field(),
    SerializeStruct: serialize_field(&'static str),
    SerializeStructVariant: serialize_field(&'static str),
}

impl ser::SerializeMap for Range {
    type Ok = ();
    type Error = OutOfRange;

    fn serialize_key<T: Serialize + ?Sized>(&mut self, _: &T) -> Result<(), OutOfRange> {
        Ok(())
    }

    fn serialize_value<T: Serialize + ?Sized>(&mut self, value: &T) -> Result<(), OutOfRange> {
        value.serialize(*self)
    }

    fn end(self) -> Result<(), OutOfRange> {
        Ok(())
    }
}

impl Serializer for Range {
    type Ok = ();
    type Error = OutOfRange;
    type SerializeSeq = Self;
    type SerializeTuple = Self;
    type SerializeTupleStruct = Self;
    type SerializeTupleVariant = Self;
    type SerializeMap = Self;
    type SerializeStruct = Self;
    type SerializeStructVariant = Self;

    accept! {
        serialize_bool: bool,
        serialize_i8: i8,
        serialize_i16: i16,
        serialize_i32: i32,
        serialize_i64: i64,
        serialize_u8: u8,
        serialize_u16: u16,
        serialize_u64: u64,
        serialize_f32: f32,
        serialize_f64: f64,
        serialize_char: char,
        serialize_str: &str,
        serialize_bytes: &[u8],
        serialize_unit_struct: &'static str,
    }

    fn serialize_u32(self, value: u32) -> Result<(), OutOfRange> {
        if value > MAX {
            return Err(OutOfRange(format!(
                "{value} is out of range for a uinteger, which ends at {MAX}"
            )));
        }
        Ok(())
    }

    fn serialize_none(self) -> Result<(), OutOfRange> {
        Ok(())
    }

    fn serialize_some<T: Serialize + ?Sized>(self, value: &T) -> Result<(), OutOfRange> {
        value.serialize(self)
    }

    fn serialize_unit(self) -> Result<(), OutOfRange> {
        Ok(())
    }

    fn serialize_unit_variant(
        self,
        _: &'static str,
        _: u32,
        _: &'static str,
    ) -> Result<(), OutOfRange> {
        Ok(())
    }

    fn serialize_newtype_struct<T: Serialize + ?Sized>(
        self,
        _: &'static str,
        value: &T,
    ) -> Result<(), OutOfRange> {
        value.serialize(self)
    }

    fn serialize_newtype_variant<T: Serialize + ?Sized>(
        self,
        _: &'static str,
        _: u32,
        _: &'static str,
        value: &T,
    ) -> Result<(), OutOfRange> {
        value.serialize(self)
    }

    fn serialize_seq(self, _: Option<usize>) -> Result<Self, OutOfRange> {
        Ok(self)
    }

    fn serialize_tuple(self, _: usize) -> Result<Self, OutOfRange> {
        Ok(self)
    }

    fn serialize_tuple_struct(self, _: &'static str, _: usize) -> Result<Self, OutOfRange> {
        Ok(self)
    }

    fn serialize_tuple_variant(
        self,
        _: &'static str,
        _: u32,
        _: &'static str,
        _: usize,
    ) -> Result<Self, OutOfRange> {
        Ok(self)
    }

    fn serialize_map(self, _: Option<usize>) -> Result<Self, OutOfRange> {
        Ok(self)
    }

    fn serialize_struct(self, _: &'static str, _: usize) -> Result<Self, OutOfRange> {
        Ok(self)
    }

    fn serialize_struct_variant(
        self,
        _: &'static str,
        _: u32,
        _: &'static str,
        _: usize,
    ) -> Result<Self, OutOfRange> {
        Ok(self)
    }
}
