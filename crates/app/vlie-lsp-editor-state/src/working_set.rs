// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Per-workspace-root working-set selection installed in the language server
//! outside tracked Salsa queries (`REQ-9907`).

use std::path::{Path, PathBuf};

use vlie_core::FileId;
use vlie_salsa::VlieDatabase;
use vlie_vfs::FileLanguage;

/// Per-workspace-root working-set selection installed from the accepted scan,
/// kept outside Salsa so delivery and background jobs can consult it without
/// mutating tracked inputs (`REQ-9907`).
///
/// Each root retains its [`vlie_workspace::WorkingSet`], its bootstrapped
/// [`vlie_workspace::RootModules`], and its root-local
/// [`vlie_workspace::SourceLayout`] claims header so overlapping workspace
/// folders always resolve both bootstrapped and post-bootstrap files against
/// their deepest owning root's own module ownership (including explicit
/// unclaimed catch-all membership), regardless of workspace-folder order.
#[derive(Clone, Debug, Default)]
pub struct WorkingSets {
    modules: ModuleWorkingSets,
    /// Each root's bootstrapped file ownership, in the order of its roots.
    file_modules: Vec<vlie_workspace::RootModules>,
    /// Each root's claims, which place a file created after bootstrap.
    layouts: Vec<vlie_workspace::SourceLayout>,
}

impl WorkingSets {
    /// Forget every root, which restricts nothing until a scan installs
    /// the roots again.
    pub fn clear(&mut self) {
        *self = Self::default();
    }

    /// Install the selection of one workspace root and what its scan found.
    pub fn push(
        &mut self,
        root: PathBuf,
        selection: vlie_workspace::WorkingSet,
        file_modules: vlie_workspace::RootModules,
        layout: vlie_workspace::SourceLayout,
    ) {
        self.modules.roots.push(root);
        self.modules.selections.push(selection);
        self.file_modules.push(file_modules);
        self.layouts.push(layout);
    }

    /// The patterns in force, root by root.
    pub fn patterns(&self) -> Vec<String> {
        self.modules
            .selections
            .iter()
            .flat_map(|selection| selection.patterns().iter().cloned())
            .collect()
    }

    /// Lightweight snapshot of each root's module working-set selection for
    /// background diagnostic jobs (`REQ-9907`).
    pub fn module_selection(&self) -> ModuleWorkingSets {
        self.modules.clone()
    }

    /// Whether the working set of the deepest root that holds `path`
    /// includes the module that owns `file`. A file under no root, or under
    /// a root without a working set, is included.
    pub fn contains_file(
        &self,
        db: &VlieDatabase,
        file: FileId,
        path: &Path,
        language: FileLanguage,
    ) -> bool {
        let Some((index, selection)) = self.modules.restriction_at(path) else {
            return true;
        };
        if let Some(root_module) = self.file_modules[index].module_of(file) {
            return selection.includes_module(root_module);
        }
        if let Some(claimed_module) = self.layouts[index].module_at(path, language) {
            return selection.includes_module(claimed_module);
        }
        let module = db
            .module_assignments()
            .and_then(|assignments| assignments.module_of(db, file));
        let model_id = module.as_deref().map(|m| {
            db.compiler_options()
                .map_or(m, |opts| opts.model_module_id(db, m))
        });
        selection.includes_module(model_id)
    }
}

/// Lightweight per-workspace-root module working-set selection captured for
/// background diagnostic jobs (`REQ-9907`).
#[derive(Clone, Debug, Default)]
pub struct ModuleWorkingSets {
    roots: Vec<PathBuf>,
    /// The selection of each root, in the order of `roots`.
    selections: Vec<vlie_workspace::WorkingSet>,
}

impl ModuleWorkingSets {
    /// Whether compilation diagnostics for `module` (whose build descriptor is
    /// `descriptor`, when known) belong to the active working set.
    pub fn contains_module(&self, module: Option<&str>, descriptor: Option<&Path>) -> bool {
        match descriptor {
            Some(path) => self
                .restriction_at(path)
                .is_none_or(|(_, selection)| selection.includes_module(module)),
            None => {
                self.selections.is_empty()
                    || self
                        .selections
                        .iter()
                        .any(|selection| selection.includes_module(module))
            }
        }
    }

    /// The index and the selection of the deepest root that holds `path`,
    /// or `None` when no working set restricts it.
    fn restriction_at(&self, path: &Path) -> Option<(usize, &vlie_workspace::WorkingSet)> {
        // Finding the root reads the disk, which an unrestricted workspace
        // never needs.
        if self
            .selections
            .iter()
            .all(vlie_workspace::WorkingSet::is_unrestricted)
        {
            return None;
        }
        let owner = vlie_sync_inputs::folder_holding(&self.roots, path)?;
        let index = self.roots.iter().position(|root| *root == owner)?;
        let selection = &self.selections[index];
        (!selection.is_unrestricted()).then_some((index, selection))
    }
}
