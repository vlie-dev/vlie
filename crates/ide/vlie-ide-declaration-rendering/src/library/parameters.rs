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
/// declaration of, and for every member when the class has no source.
pub fn source_parameter_names(
    db: &dyn Db,
    jar_index: u32,
    class_path: &SmolStr,
) -> Option<MemberParameterNames> {
    let classpath = db.classpath()?;
    let jar = classpath.jars(db).get(jar_index as usize)?.jar_id(db);
    let class_path = vlie_salsa::InternedPath::new(db, class_path.clone());
    Some(source_parameters(db, jar, class_path))
}

/// [`source_parameter_names`], memoized per class so a completion over a
/// class's methods reads and parses its source once.
#[salsa::tracked(lru = 512, returns(clone))]
fn source_parameters<'db>(
    db: &'db dyn Db,
    jar: vlie_salsa::JarId<'db>,
    class_path: vlie_salsa::InternedPath<'db>,
) -> MemberParameterNames {
    let none: MemberParameterNames = Arc::from([]);
    let Some(classpath) = db.classpath() else {
        return none;
    };
    let Some(jar_index) = classpath
        .jars(db)
        .iter()
        .position(|entry| entry.jar_id(db) == jar)
    else {
        return none;
    };
    let class_path = class_path.path(db);
    let Some(stub) = class_stub(db, jar_index as u32, &class_path) else {
        return none;
    };
    let (package, classes) = match stub.fqn.rsplit_once('.') {
        Some((package, classes)) => (package, classes),
        None => ("", stub.fqn.as_str()),
    };
    let classes: Box<[SmolStr]> = classes.split('$').map(SmolStr::new).collect();
    let top = if package.is_empty() {
        classes[0].to_string()
    } else {
        format!("{package}.{}", classes[0])
    };
    let Some(entry) = classpath.jars(db).get(jar_index) else {
        return none;
    };
    let index = vlie_library_index::jar_class_index(db, entry.jar_id(db));
    let Some(top_path) = index.class_path_for(&top) else {
        return none;
    };
    let source = class_stub(db, jar_index as u32, &SmolStr::new(top_path))
        .and_then(|stub| source_document(db, entry, top_path, &top, &stub));
    let Some((_, parsed)) = source else {
        return none;
    };
    let fqn = FqName::new(package.into(), classes);
    let Some(class) = vlie_declaration_index::class_item_for_fqn(&parsed.tree, &fqn) else {
        return none;
    };
    matching_parameter_names(class, &stub.members, parsed.language)
}

/// The parameter names of the declaration in the source `class` that each of
/// `members` is the compiled form of.
pub(super) fn matching_parameter_names(
    class: &vlie_item_tree::ClassItem,
    members: &[MemberStub],
    language: Language,
) -> MemberParameterNames {
    let declarations = Declarations::of_class(class, true, language);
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
