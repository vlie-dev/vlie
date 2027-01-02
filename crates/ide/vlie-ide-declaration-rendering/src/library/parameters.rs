// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The parameter names a library class's source gives its members.

use std::sync::Arc;

use smol_str::SmolStr;
use vlie_binary_declarations::MemberStub;
use vlie_core::Language;
use vlie_salsa::{Db, FqName};

use super::matching::Declarations;
use super::{class_stub, source_document};

/// The parameter names a source archive gives each member of a class, by
/// the member's index in the class's stub.
pub type MemberParameterNames = Arc<[Option<Arc<[SmolStr]>>]>;

/// The parameter names of each member of the library class at `class_path`
/// in the `jar_index`-th archive, by member index, that the class's source
/// archive gives; `None` for a member the archive has no matching
/// declaration of, and for every member when the class has no source. Returns
/// `None` when the archive or class is unavailable.
pub fn source_parameter_names(
    db: &dyn Db,
    jar_index: u32,
    class_path: &SmolStr,
) -> Option<MemberParameterNames> {
    let classpath = db.classpath()?;
    let jar = classpath.jars(db).get(jar_index as usize)?.jar_id(db);
    let class_path = vlie_salsa::InternedPath::new(db, class_path.clone());
    source_parameters(db, jar, class_path)
}

/// [`source_parameter_names`], memoized per class so a completion over a
/// class's methods reads and parses its source once.
#[salsa::tracked(lru = 512, returns(clone))]
fn source_parameters<'db>(
    db: &'db dyn Db,
    jar: vlie_salsa::JarId<'db>,
    class_path: vlie_salsa::InternedPath<'db>,
) -> Option<MemberParameterNames> {
    let entries = db.classpath()?.jars(db);
    let jar_index = entries.iter().position(|entry| entry.jar_id(db) == jar)?;
    let archive_index = u32::try_from(jar_index).ok()?;
    let class_path = class_path.path(db);
    let stub = class_stub(db, archive_index, &class_path)?;
    let entry = &entries[jar_index];
    let index = vlie_library_index::jar_class_index(db, entry.jar_id(db));
    let Some(name) = vlie_library_index::archive_class_name(db, jar, &stub.fqn) else {
        return Some(vec![None; stub.members.len()].into());
    };
    let classes: Box<[SmolStr]> = name.fqn[name.package.len()..]
        .trim_start_matches('.')
        .split('.')
        .map(SmolStr::new)
        .collect();
    let top = if name.package.is_empty() {
        classes.first()?.to_string()
    } else {
        format!("{}.{}", name.package, classes.first()?)
    };
    let fqn = FqName::new(name.package, classes);
    let matched = index.class_path_for(&top).and_then(|top_path| {
        let top_stub = class_stub(db, archive_index, &SmolStr::new(top_path))?;
        let (_, parsed) = source_document(
            db,
            entry,
            top_path,
            &top,
            &top_stub,
            super::source_reader(db),
        )?;
        let class = vlie_declaration_index::class_item_for_fqn(&parsed.tree, &fqn)?;
        Some(matching_parameter_names(
            class,
            &stub.members,
            parsed.language,
        ))
    });
    Some(matched.unwrap_or_else(|| vec![None; stub.members.len()].into()))
}

/// The parameter names of the declaration in the source `class` that each of
/// `members` is the compiled form of.
pub fn matching_parameter_names(
    class: &vlie_item_tree::ClassItem,
    members: &[MemberStub],
    language: Language,
) -> MemberParameterNames {
    let declarations = Declarations::of_class(class, true, language, None);
    let names = |member| {
        let (params, _) = declarations.of(member)?.callable()?;
        Some(params.iter().map(|p| p.name.as_str().into()).collect())
    };
    members.iter().map(names).collect()
}

/// Keep the parameter names of at most `cap` classes.
pub fn set_parameter_memo_capacity(db: &mut dyn Db, cap: usize) {
    source_parameters::set_lru_capacity(db, cap);
}
