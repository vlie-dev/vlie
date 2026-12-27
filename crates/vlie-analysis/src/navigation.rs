// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Semantic symbol lookup shared by reference indexing and navigation.

mod companion;
mod declarations;
mod lookup;
mod qualified;
mod targets;

pub use companion::unnamed_companion_at;
pub use declarations::*;
pub use lookup::*;
pub use qualified::*;
pub use targets::*;
