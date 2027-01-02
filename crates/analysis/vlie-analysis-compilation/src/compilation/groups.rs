// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The compilations of each build module, by the options, language level and
//! platform they compile with, and the modules each compiles or patches.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use smol_str::SmolStr;
use vlie_diagnostics::{JavacStage, Severity};
use vlie_salsa::{Db, JavacOptions, OptionsOwner};

use super::options_module;

/// The compilations of one build module that compile with one set of javac
/// options at one language level against one JDK platform: the options, the
/// class views of those compilations, their level, their platform, and —
/// when compilations are recorded — the named modules they compile or patch.
pub(super) struct OptionGroup<'db> {
    pub(super) javac: Arc<JavacOptions>,
    pub(super) class_output_present: Option<bool>,
    pub(super) unpinned: bool,
    pub(super) views: Vec<vlie_declaration_index::ClassViewKey<'db>>,
    /// The compilation each of `views` is of, empty for a module the model
    /// lists none for and for the default options.
    pub(super) compilations: Vec<vlie_salsa::CompilationId>,
    pub(super) versions: Option<vlie_core::TargetVersions>,
    pub(super) compiled: Option<BTreeSet<SmolStr>>,
    pub(super) patched: Option<BTreeSet<SmolStr>>,
    /// The JDK platform archive the compilations read, `None` for the
    /// workspace's.
    pub(super) platform: Option<vlie_salsa::PlatformArchive>,
}

impl OptionGroup<'_> {
    /// The group of the options `javac`, which no compilation of the model
    /// is known to compile with.
    pub(super) fn pooled(javac: &Arc<JavacOptions>, unpinned: bool) -> Self {
        Self {
            javac: Arc::clone(javac),
            class_output_present: Some(javac.output_dir.is_some()),
            unpinned,
            views: vec![vlie_declaration_index::ClassViewKey::POOL],
            compilations: Vec::new(),
            versions: None,
            compiled: None,
            patched: None,
            platform: None,
        }
    }
}

/// The option groups of the build module `module`, in the order of its
/// compilations: each compilation compiles with its own options where the
/// model records them (ADR-0615), else with the module's. A module the
/// model lists no compilation for compiles with its own options through
/// the pool's view, and a compilation with neither compiles with the
/// default options, which the default's run checks.
pub(super) fn option_groups<'db>(
    db: &'db dyn Db,
    options: vlie_salsa::CompilerOptions,
    module: &SmolStr,
    compilation_levels: &BTreeMap<vlie_salsa::CompilationId, vlie_core::TargetVersions>,
    descriptors: &[(Option<SmolStr>, Option<vlie_salsa::CompilationId>, SmolStr)],
    compilation_patched: &BTreeMap<vlie_salsa::CompilationId, BTreeSet<SmolStr>>,
) -> Vec<OptionGroup<'db>> {
    let own = options.by_module(db).get(module);
    let compilations: Vec<_> = db
        .file_compilations()
        .into_iter()
        .flat_map(|fc| fc.compilations(db))
        .filter(|(id, _)| id.module == *module)
        .collect();
    if compilations.is_empty() {
        let unpinned = options.unpinned_modules(db).contains(module);
        return own
            .map(|javac| OptionGroup::pooled(javac, unpinned))
            .into_iter()
            .collect();
    }
    let mut groups: Vec<OptionGroup<'db>> = Vec::new();
    for (id, compilation) in compilations {
        let Some(javac) = options.by_compilation(db).get(id).or(own) else {
            continue;
        };
        // A compilation with zero Java files (no language level recorded)
        // never invokes `javac` under Maven/Gradle, so skip its option checks
        // and never mix another compilation's level with its flags.
        let Some(&levels) = compilation_levels.get(id) else {
            continue;
        };
        let view = vlie_declaration_index::ClassViewKey::of_compilation(db, id.clone());
        let compiled: Option<BTreeSet<SmolStr>> = Some(
            descriptors
                .iter()
                .filter(|(_, comp, _)| comp.as_ref() == Some(id))
                .map(|(_, _, name)| name.clone())
                .collect(),
        );
        let patched: Option<BTreeSet<SmolStr>> =
            Some(compilation_patched.get(id).cloned().unwrap_or_default());
        // The checks that read the JDK's modules read the platform and
        // release of the group's compilations, so compilations that read
        // another JDK view, by `--release` or toolchain, are a group of
        // their own.
        let platform = compilation.platform.clone();
        let class_output_present = if javac.output_dir.is_some() {
            Some(true)
        } else {
            compilation.class_output_dir.presence()
        };
        let unpinned = options.unpinned_compilations(db).contains(id);
        match groups.iter_mut().find(|g| {
            g.javac == *javac
                && g.compiled == compiled
                && g.patched == patched
                && g.versions == Some(levels)
                && g.platform == platform
                && g.class_output_present == class_output_present
                && g.unpinned == unpinned
        }) {
            Some(group) => {
                group.views.push(view);
                group.compilations.push(id.clone());
            }
            None => groups.push(OptionGroup {
                javac: Arc::clone(javac),
                class_output_present,
                unpinned,
                views: vec![view],
                compilations: vec![id.clone()],
                versions: Some(levels),
                compiled,
                patched,
                platform,
            }),
        }
    }
    groups
}

/// Each named module a compilation compiles, with its descriptor and that
/// compilation, `None` when the project model names none.
///
/// After a syntax error javac's `JavaCompiler.compile` hands `initModules` no
/// file, so the compilation compiles the unnamed module, and a descriptor
/// with one declares no module. An error in another file of the compilation
/// has the same effect there and none here, where no check reads the text of
/// a file that isn't a descriptor.
pub(super) fn compiled_modules(
    db: &dyn Db,
) -> Vec<(
    vlie_core::FileId,
    Option<vlie_salsa::CompilationId>,
    SmolStr,
)> {
    let mut modules = vlie_analysis_modules::module_graph::descriptor_modules(db);
    modules.retain(|(file, _, _)| {
        db.lookup_file(*file)
            .is_some_and(|source| !has_syntax_error(db, source))
    });
    modules
}

/// Whether javac's lexer or parser reports an error in `file`.
#[salsa::tracked]
fn has_syntax_error(db: &dyn Db, file: vlie_salsa::SourceFile) -> bool {
    vlie_parse_queries::queries::syntax_diagnostics(db, file)
        .iter()
        .any(|found| {
            found.kind.default_severity() == Severity::Error
                && matches!(
                    found.javac_stage(),
                    Some(JavacStage::Lexer | JavacStage::Parser | JavacStage::Syntax)
                )
        })
}

/// The language level each compilation compiles at, by the build module whose
/// options compile it, `None` for the default options: the level of its
/// first file, as every file of one compilation shares it.
pub(super) fn module_levels(db: &dyn Db) -> BTreeMap<Option<SmolStr>, vlie_core::TargetVersions> {
    let mut levels = BTreeMap::new();
    for file in java_files(db) {
        levels
            .entry(options_module(db, file))
            .or_insert_with(|| vlie_salsa::resolve_target_versions(db, file));
    }
    levels
}

/// The language level each compilation compiles at: the level of its first
/// Java file, as every file of one compilation shares it.
pub(super) fn compilation_levels(
    db: &dyn Db,
) -> BTreeMap<vlie_salsa::CompilationId, vlie_core::TargetVersions> {
    let mut levels = BTreeMap::new();
    let Some(compilations) = db.file_compilations() else {
        return levels;
    };
    for file in java_files(db) {
        if let Some(id) = compilations.compilation_of(db, file) {
            levels
                .entry(id)
                .or_insert_with(|| vlie_salsa::resolve_target_versions(db, file));
        }
    }
    levels
}

/// The workspace's Java files, in its order.
fn java_files(db: &dyn Db) -> Vec<vlie_core::FileId> {
    let Some(workspace) = db.workspace() else {
        return Vec::new();
    };
    workspace
        .files(db)
        .iter()
        .copied()
        .filter(|&file| {
            db.lookup_file(file)
                .is_some_and(|source| source.language(db) == vlie_core::Language::Java)
        })
        .collect()
}

/// The modules the files of each compilation are patched into, by the build
/// module whose options compile them, `None` for the default options.
pub(super) fn patched_modules(db: &dyn Db) -> BTreeMap<Option<SmolStr>, BTreeSet<SmolStr>> {
    let mut patched: BTreeMap<_, BTreeSet<_>> = Default::default();
    let Some(placements) = db.module_placements() else {
        return patched;
    };
    for (&file, placement) in placements.by_file(db) {
        let vlie_salsa::ModulePlacement::Patch { name } = placement else {
            continue;
        };
        patched
            .entry(options_module(db, file))
            .or_default()
            .insert(name.clone());
    }
    patched
}

/// The named modules each compilation patches via `--patch-module`.
pub(super) fn patched_compilations(
    db: &dyn Db,
) -> BTreeMap<vlie_salsa::CompilationId, BTreeSet<SmolStr>> {
    let mut patched: BTreeMap<_, BTreeSet<_>> = Default::default();
    let (Some(placements), Some(compilations)) = (db.module_placements(), db.file_compilations())
    else {
        return patched;
    };
    for (&file, placement) in placements.by_file(db) {
        let vlie_salsa::ModulePlacement::Patch { name } = placement else {
            continue;
        };
        if let Some(compilation) = compilations.compilation_of(db, file) {
            patched.entry(compilation).or_default().insert(name.clone());
        }
    }
    patched
}

/// Whether some workspace file compiles with the default options.
pub(super) fn default_compiles_a_file(db: &dyn Db, options: vlie_salsa::CompilerOptions) -> bool {
    if options.by_module(db).is_empty() && options.by_compilation(db).is_empty() {
        return true;
    }
    db.workspace().is_some_and(|workspace| {
        workspace
            .files(db)
            .iter()
            .any(|&file| options.owner_of(db, file) == OptionsOwner::Default)
    })
}

/// The modules the project model places a file in on a module source path.
pub(super) fn source_path_modules(db: &dyn Db) -> BTreeSet<SmolStr> {
    let Some(placements) = db.module_placements() else {
        return Default::default();
    };
    placements
        .by_file(db)
        .values()
        .filter_map(|placement| match placement {
            vlie_salsa::ModulePlacement::SourcePath { name, .. } => Some(name.clone()),
            _ => None,
        })
        .collect()
}
