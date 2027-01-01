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
