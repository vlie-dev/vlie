// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Expression evaluation and post-child completion for the inference worklist.

mod eval;
mod post;

pub use eval::{eval_one, infer_expr};
pub use post::post_expr;
