// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The positions that use a symbol only its own file can name (REQ-3900).

use std::collections::BTreeSet;
use std::path::Path;

use super::super::Facts;
use super::super::schema::Pos;
use super::{LOCAL_KINDS, spread};

impl Facts {
    /// The positions in `file` that use a private method or field, or a local
    /// variable or parameter, as the position rule takes them for `count`.
    pub(crate) fn private_symbol_positions(&self, file: &Path, count: usize) -> Vec<Pos> {
        let file = self.relative(file);
        let decls = self.decl_index();
        let found: BTreeSet<Pos> = self
            .refs
            .iter()
            .filter(|r| r.file == file)
            .filter(|r| {
                let Some(decl) = r
                    .target_file
                    .as_deref()
                    .and_then(|f| decls.get(&(f, r.sym.as_str())))
                else {
                    return false;
                };
                let kind = r.target_kind.as_str();
                LOCAL_KINDS.contains(&kind)
                    || (["method", "field"].contains(&kind) && decl.access == "private")
            })
            .map(|r| r.range.start())
            .collect();
        let found: Vec<Pos> = found.into_iter().collect();
        spread(found.len(), count)
            .into_iter()
            .map(|i| found[i])
            .collect()
    }
}
