// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The type of an untyped integer constant inside the solver: what a
//! constraint on it says, and what it settles to.

mod approximation;
mod reduction;

use crate::capture::Types;
use vlie_type_model::{IntegerConstant, PrimitiveType, Type, TypeKind};

const CLASSES: &str = "
    class Box<T>
    class Pair<A, B>
";

impl<'db> Types<'db> {
    /// The type of the constant `value`, or of an operator's result for `None`.
    fn constant(self, value: Option<i64>, unsigned: bool) -> Type<'db> {
        self.non_null(TypeKind::IntegerLiteral(IntegerConstant {
            value,
            unsigned,
        }))
    }

    /// The type of the signed constant `value`.
    fn literal(self, value: i64) -> Type<'db> {
        self.constant(Some(value), false)
    }

    fn number(self, primitive: PrimitiveType) -> Type<'db> {
        vlie_type_views::kotlin_view::value_type(self.db, self.view, primitive)
    }

    fn int(self) -> Type<'db> {
        self.number(PrimitiveType::Int)
    }

    fn long(self) -> Type<'db> {
        self.number(PrimitiveType::Long)
    }

    fn byte(self) -> Type<'db> {
        self.number(PrimitiveType::Byte)
    }
}
