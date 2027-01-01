// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The Starlark bindings for the declared script API.

mod receiver;
mod value;

pub(crate) use receiver::Me;
pub use value::globals;
pub(crate) use vlie_script_api::hint;
use vlie_script_api::{TYPES, Type, describe};
