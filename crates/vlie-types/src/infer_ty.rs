// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Inference-only transient type, used solely within a single `inference` call.

use crate::kind::Type;

/// Arena index into the inference variable table of a single `inference`
/// call. Not Salsa-interned and not globally meaningful — only valid for the
/// lifetime of the inference pass that allocated it.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct InferenceVarId(u32);

impl InferenceVarId {
    pub fn new(index: u32) -> Self {
        Self(index)
    }

    pub fn index(self) -> u32 {
        self.0
    }
}

/// A type as seen during inference: either already resolved, an unsolved
/// variable, or a numeric literal awaiting a default.
///
/// `InferTy` is solver state, not a stable semantic fact — it never appears
/// in a Salsa query output. Inference fixup resolves every `InferTy` to a
/// [`Type`]: unsolved [`InferTy::Var`]s become `Error`, and literals resolve
/// to their expected type or their own suffix-implied default (`Int` for
/// `IntLiteral`, `Long` for `LongLiteral`, `Float` for `FloatLiteral`,
/// `Double` for `DoubleLiteral`).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum InferTy<'db> {
    Resolved(Type<'db>),
    Var(InferenceVarId),
    /// An `int`-typed integer literal (`1`) — no `L`/`l` suffix.
    IntLiteral,
    /// A `long`-typed integer literal (`1L`, `1l`).
    LongLiteral,
    /// A `float`-typed floating-point literal (`1f`, `1F`).
    FloatLiteral,
    /// A `double`-typed floating-point literal (`1.0`, `1d`, `1D`) —
    /// Java/Kotlin's default floating-point type when no suffix is written.
    DoubleLiteral,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::primitive::PrimitiveType;
    use vlie_salsa::TestDb;

    #[test]
    fn inference_var_id_round_trips_index() {
        let id = InferenceVarId::new(7);
        assert_eq!(id.index(), 7);
    }

    #[test]
    fn distinct_indices_are_not_equal() {
        assert_ne!(InferenceVarId::new(0), InferenceVarId::new(1));
    }

    #[test]
    fn var_wraps_inference_var_id() {
        let ty = InferTy::Var(InferenceVarId::new(3));
        assert_eq!(ty, InferTy::Var(InferenceVarId::new(3)));
        assert_ne!(ty, InferTy::Var(InferenceVarId::new(4)));
    }

    #[test]
    fn int_and_float_literal_are_distinct() {
        let int_literal: InferTy<'static> = InferTy::IntLiteral;
        assert_ne!(int_literal, InferTy::FloatLiteral);
    }

    #[test]
    fn type_into_infer_ty_wraps_as_resolved() {
        let db = TestDb::default();
        let ty = Type::new_primitive(db.db(), PrimitiveType::Int);
        assert_eq!(ty.into_infer_ty(), InferTy::Resolved(ty));
    }

    #[test]
    fn infer_ty_does_not_implement_salsa_value() {
        // Static compile-time enforcement of REQ-2007: `InferTy` must not
        // implement `salsa::SalsaValue`. Direct-receiver resolution selects
        // `IsSalsaValue` when `T: salsa::SalsaValue` and falls back to
        // `NotSalsaValue` on `&Check<T>` otherwise. Checking both `Type`
        // (positive) and `InferTy` (negative) guarantees the probe itself
        // cannot pass vacuously.
        struct Check<T>(std::marker::PhantomData<T>);
        struct ImplementsSalsaValue;
        struct DoesNotImplementSalsaValue;

        trait IsSalsaValue {
            fn probe(self) -> ImplementsSalsaValue;
        }
        impl<T: salsa::SalsaValue> IsSalsaValue for Check<T> {
            fn probe(self) -> ImplementsSalsaValue {
                ImplementsSalsaValue
            }
        }

        trait NotSalsaValue {
            fn probe(&self) -> DoesNotImplementSalsaValue;
        }
        impl<T> NotSalsaValue for Check<T> {
            fn probe(&self) -> DoesNotImplementSalsaValue {
                DoesNotImplementSalsaValue
            }
        }

        let _: ImplementsSalsaValue = Check::<Type<'static>>(std::marker::PhantomData).probe();
        let _: DoesNotImplementSalsaValue =
            Check::<InferTy<'static>>(std::marker::PhantomData).probe();
    }
}
