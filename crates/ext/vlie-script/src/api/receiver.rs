// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The object of a method call, which records its type on the run.
//!
//! An argument error names the call and the parameter alone. The object is
//! unpacked before the arguments are bound, so what it records says which
//! type's call refused them.

use std::ops::Deref;

use starlark::typing::Ty;
use starlark::values::type_repr::StarlarkTypeRepr;
use starlark::values::{UnpackValue, Value, ValueLike};

use crate::declaration::DeclarationValue;
use crate::file::FileValue;
use crate::workspace::WorkspaceValue;
use vlie_script_execution::run::Run;

/// A host value with methods.
pub(crate) trait Receiver {
    /// The name its type is declared by.
    const OWNER: &'static str;

    fn run(&self) -> &Run;
}

impl Receiver for crate::edits::tx::TransactionValue {
    const OWNER: &'static str = "tx";

    fn run(&self) -> &Run {
        &self.run
    }
}

impl Receiver for WorkspaceValue {
    const OWNER: &'static str = "workspace";

    fn run(&self) -> &Run {
        &self.run
    }
}

impl Receiver for crate::edits::EditsValue {
    const OWNER: &'static str = "edits";

    fn run(&self) -> &Run {
        &self.run
    }
}

impl Receiver for FileValue {
    const OWNER: &'static str = "file";

    fn run(&self) -> &Run {
        &self.run
    }
}

impl Receiver for DeclarationValue {
    const OWNER: &'static str = "Declaration";

    fn run(&self) -> &Run {
        &self.run
    }
}

/// The `this` of a method.
pub(crate) struct Me<'v, T>(&'v T);

impl<T> Deref for Me<'_, T> {
    type Target = T;

    fn deref(&self) -> &T {
        self.0
    }
}

impl<T: StarlarkTypeRepr> StarlarkTypeRepr for Me<'_, T> {
    type Canonical = T::Canonical;

    fn starlark_type_repr() -> Ty {
        T::starlark_type_repr()
    }
}

impl<'v, T> UnpackValue<'v> for Me<'v, T>
where
    T: Receiver + starlark::values::StarlarkValue<'v>,
{
    type Error = starlark::Error;

    fn unpack_value_impl(value: Value<'v>) -> starlark::Result<Option<Self>> {
        Ok(value.downcast_ref::<T>().map(|this| {
            this.run().calling(T::OWNER);
            Me(this)
        }))
    }
}
