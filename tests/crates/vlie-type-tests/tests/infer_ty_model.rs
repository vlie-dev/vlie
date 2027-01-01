// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_test_support as _;
use vlie_type_model::{InferTy, InferenceVarId, Type};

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
