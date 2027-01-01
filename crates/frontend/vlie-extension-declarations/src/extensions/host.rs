// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Host discovery, annotation-processor filtering, and per-plugin evaluation
//! for Java declaration extensions.

#[cfg(feature = "test-utils")]
use std::cell::Cell;
use std::panic::AssertUnwindSafe;

use rustc_hash::{FxHashMap, FxHashSet};
use smol_str::SmolStr;
use vlie_extension_abi as api;
use vlie_salsa::{Db, SourceFile};

use crate::api_model::class_decl;
use vlie_declaration_index::decl_queries::{ClassViewKey, archives_in};
use vlie_declaration_types::ItemLoc;
use vlie_item_tree::item_tree::{Annotation, ClassItem, ImportItem, Item, ItemTree, MemberItem};

use super::config::{extension_config, file_context};

/// The service a processor provides.
const PROCESSOR_SERVICE: &str = "javax.annotation.processing.Processor";

#[cfg(feature = "test-utils")]
thread_local! {
    static PREFILTER_FILE_CONTEXT_CALLS: Cell<usize> = const { Cell::new(0) };
    static PREFILTER_CLASS_DECL_CALLS: Cell<usize> = const { Cell::new(0) };
}

#[cfg(feature = "test-utils")]
/// Reset per-thread prefilter work counters.
pub fn reset_prefilter_counters() {
    PREFILTER_FILE_CONTEXT_CALLS.with(|c| c.set(0));
    PREFILTER_CLASS_DECL_CALLS.with(|c| c.set(0));
}

#[cfg(feature = "test-utils")]
/// Number of file contexts and class declarations constructed.
pub fn prefilter_counters() -> (usize, usize) {
    (
        PREFILTER_FILE_CONTEXT_CALLS.with(Cell::get),
        PREFILTER_CLASS_DECL_CALLS.with(Cell::get),
    )
}

/// The structural description of one extension. This query backdates when
/// another extension's identity changes.
#[salsa::tracked(returns(ref))]
pub(super) fn loaded_extension<'db>(
    db: &'db dyn Db,
    id: vlie_salsa::Name<'db>,
) -> Option<api::ExtensionInfo> {
    db.active_extensions()
        .extensions
        .iter()
        .find(|extension| extension.id == id.text(db))
        .cloned()
}

/// Whether `file`'s compilation runs the annotation processor `processor`:
/// it doesn't pass `-proc:none`, a `-processor` list names it when one is
/// given, and its processor path, or its class path when it has none, lists
/// it among the processor service's providers (REQ-1446).
fn processor_runs(db: &dyn Db, file: SourceFile, processor: &str) -> bool {
    let file_id = file.file_id(db);
    let javac = vlie_salsa::javac_options_of(db, file_id);
    if javac.proc.as_deref() == Some("none") || javac.processor_module_path {
        return false;
    }
    if let Some(named) = &javac.processors
        && !named.iter().any(|n| n == processor)
    {
        return false;
    }
    let lists_it = |jar: vlie_salsa::JarId<'_>| {
        vlie_library_index::service_providers(db, jar, PROCESSOR_SERVICE)
            .iter()
            .any(|p| p == processor)
    };
    if let Some(path) = &javac.processor_path {
        // An entry the build makes, such as another project's processor,
        // may be missing when Vlie reads the path; it can't stop an
        // archive that was read from holding the processor.
        let Some(options) = db.compiler_options() else {
            return false;
        };
        return options
            .processor_archives(db)
            .iter()
            .filter(|entry| path.contains(&entry.path))
            .any(|entry| lists_it(entry.jar_id(db)));
    }
    let Some(classpath) = db.classpath() else {
        return false;
    };
    let jars = classpath.jars(db);
    archives_in(db, ClassViewKey::of_file(db, file_id))
        .into_iter()
        .filter_map(|index| jars.get(index as usize))
        .any(|entry| lists_it(entry.jar_id(db)))
}

/// The identities of the extensions enabled in this file, in host order.
/// Content changes do not change this list; each plugin output tracks its
/// own descriptor independently.
#[salsa::tracked(returns(ref))]
pub(super) fn enabled_extensions(db: &dyn Db, file: SourceFile) -> Box<[SmolStr]> {
    if file.language(db) != vlie_salsa::Language::Java {
        return Box::default();
    }
    let active = db.active_extensions();
    active
        .extensions
        .iter()
        .filter(|extension| {
            if active.disable.contains(&extension.id) {
                return false;
            }
            if active.enable.contains(&extension.id) {
                return true;
            }
            match &extension.processor {
                Some(processor) => processor_runs(db, file, processor),
                None => true,
            }
        })
        .map(|extension| extension.id.clone())
        .collect()
}

pub(super) type PluginOutputs = FxHashMap<ItemLoc, Result<api::PluginOutput, api::PluginFailure>>;

/// Whether `class` (its header, record components, fields, properties,
/// methods, or constructors) carries an annotation whose simple name is in
/// `simple_names`.
fn class_may_mention_annotation(class: &ClassItem, simple_names: &FxHashSet<&str>) -> bool {
    if simple_names.is_empty() {
        return false;
    }
    let hit = |annotations: &[Annotation]| {
        annotations
            .iter()
            .any(|annotation| simple_names.contains(annotation.name.as_str()))
    };
    hit(&class.annotations)
        || class.record_components.iter().any(|c| hit(&c.annotations))
        || class.members.iter().any(|member| match member {
            MemberItem::Field(f) => hit(&f.annotations),
            MemberItem::Property(p) => hit(&p.annotations),
            MemberItem::Method(m) => hit(&m.annotations),
            MemberItem::Constructor(c) => hit(&c.annotations),
            MemberItem::EnumConstant(_)
            | MemberItem::Initializer(_)
            | MemberItem::Nested(_)
            | MemberItem::TypeAlias(_) => false,
        })
}

/// Whether any class in `tree` (nested classes included) carries an
/// annotation whose simple name is in `simple_names`.
fn tree_may_mention_annotation(tree: &ItemTree, simple_names: &FxHashSet<&str>) -> bool {
    if simple_names.is_empty() {
        return false;
    }
    let mut stack: Vec<&ClassItem> = tree
        .items
        .iter()
        .filter_map(|item| match item {
            Item::Class(class) => Some(class.as_ref()),
            _ => None,
        })
        .collect();
    while let Some(class) = stack.pop() {
        if class_may_mention_annotation(class, simple_names) {
            return true;
        }
        for member in &class.members {
            if let MemberItem::Nested(nested) = member {
                stack.push(nested.as_ref());
            }
        }
    }
    false
}

/// The outputs of one enabled plugin on a file's raw declarations. Equal
/// outputs backdate even when the plugin's executable content changes.
#[salsa::tracked(returns(ref))]
pub(super) fn plugin_outputs<'db>(
    db: &'db dyn Db,
    file: SourceFile,
    id: vlie_salsa::Name<'db>,
) -> PluginOutputs {
    let Some(extension) = loaded_extension(db, id) else {
        return PluginOutputs::default();
    };
    let config: Vec<api::ConfigFile> = if extension.config_files.is_empty() {
        Vec::new()
    } else {
        extension_config(db, file)
            .iter()
            .filter(|(name, _)| extension.config_files.contains(name))
            .map(|(_, config_file)| config_file.clone())
            .collect()
    };
    let simple_names: FxHashSet<&str> = extension
        .annotations
        .iter()
        .map(|name| {
            name.rsplit_once('.')
                .map_or(name.as_str(), |(_, last)| last)
        })
        .collect();
    if config.is_empty() && simple_names.is_empty() {
        return PluginOutputs::default();
    }
    let base = vlie_declaration_index::source_nullability::normalized_java_declarations(db, file);
    let has_import_alias = base
        .imports
        .iter()
        .any(|import| matches!(import, ImportItem::Named { alias: Some(_), .. }));
    if config.is_empty() && !has_import_alias && !tree_may_mention_annotation(base, &simple_names) {
        return PluginOutputs::default();
    }
    #[cfg(feature = "test-utils")]
    PREFILTER_FILE_CONTEXT_CALLS.with(|c| c.set(c.get() + 1));
    let context = file_context(db, file, base);
    let mut outputs = PluginOutputs::default();
    let mut pending = Vec::new();
    for (index, item) in base.items.iter().enumerate() {
        if let Item::Class(class) = item {
            pending.push((class.as_ref(), ItemLoc::top_level(index as u32), Vec::new()));
        }
    }
    while let Some((class, loc, enclosing)) = pending.pop() {
        let Some(name) = &class.name else { continue };
        if !config.is_empty()
            || has_import_alias
            || class_may_mention_annotation(class, &simple_names)
        {
            #[cfg(feature = "test-utils")]
            PREFILTER_CLASS_DECL_CALLS.with(|c| c.set(c.get() + 1));
            let mut decl = class_decl(class, name.as_str(), &enclosing, &context);
            decl.config.clone_from(&config);
            if decl.mentions_any(&extension.annotations) || !decl.config.is_empty() {
                db.unwind_if_revision_cancelled();
                let result = db
                    .extension_host()
                    .evaluate(&id.text(db), &decl, &|| revision_cancelled(db));
                // The evaluator has returned, so Salsa can unwind safely.
                db.unwind_if_revision_cancelled();
                let result = match result {
                    Ok(output) => Ok(output),
                    Err(api::CallError::Failed(failure)) => Err(failure),
                    Err(api::CallError::Cancelled) => Err(api::PluginFailure::Error(
                        api::CallError::Cancelled.to_string(),
                    )),
                };
                outputs.insert(loc.clone(), result);
            }
        }
        let mut inner = enclosing;
        inner.push(name.as_str().into());
        for (index, member) in class.members.iter().enumerate() {
            if let MemberItem::Nested(nested) = member {
                pending.push((
                    nested.as_ref(),
                    loc.clone().nested(index as u32),
                    inner.clone(),
                ));
            }
        }
    }
    outputs
}

/// Whether Salsa has cancelled `db`'s revision. It catches the unwind that
/// says so, so none crosses a plugin's frames. A cancellation stays set while
/// `db` is in the query, so a later `unwind_if_revision_cancelled` unwinds.
fn revision_cancelled(db: &dyn Db) -> bool {
    salsa::Cancelled::catch(AssertUnwindSafe(|| db.unwind_if_revision_cancelled())).is_err()
}
