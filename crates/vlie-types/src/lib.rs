// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Unified type representation for Java and Kotlin.
//!
//! All resolved types are Salsa-interned [`Type`] values for O(1) equality.
//! [`InferTy`] is the separate, transient representation used only while a
//! single body is being inferred.

pub mod constant;
mod flags;
mod infer_ty;
mod kind;
pub mod mapping;
mod nullability;
mod primitive;
mod type_arg;

pub use flags::TypeFlags;
pub use infer_ty::{InferTy, InferenceVarId};
pub use kind::{
    CaptureSite, InferVarFlavour, InferVarId, IntegerConstant, Type, TypeKind, WarningEnhancement,
    WarningEnhancementOrigin,
};
pub use nullability::Nullability;
pub use primitive::PrimitiveType;
pub use type_arg::TypeArg;
