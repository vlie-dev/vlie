// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The values `.vlie.toml` settings take when a key is unset, shared by the
//! code that applies them and by `vlie init`'s template test, so a change
//! to one fails the other (`SPC-0770`).

/// `[lint].enabled`.
pub const LINT_ENABLED: bool = true;
/// `[lint].generated`.
pub const LINT_GENERATED: bool = false;
/// `[analysis].jobs`: `0` detects the worker count.
pub const ANALYSIS_JOBS: usize = 0;
/// `[analysis].memo_scale`.
pub const MEMO_SCALE: usize = 1;
/// `[analysis].diet_trees`: the diet tree memo's capacity.
pub const DIET_TREES: usize = 1024;
/// `[analysis].memory_limit`, in MiB of resident memory. Headroom above the
/// 100,000-file cold indexing peak measured in SPC-0830.
pub const MEMORY_LIMIT_MIB: usize = 4096;
