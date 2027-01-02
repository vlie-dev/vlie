// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::sync::Arc;

use smol_str::SmolStr;
use vlie_binary_declarations::{ClassStub, KotlinMemberInfo, KotlinPropertyRole, MemberStub};
use vlie_core::Language;
use vlie_declaration_index::ClassViewKey;
use vlie_hir_queries::DefKind;
use vlie_item_tree::ItemTree;
use vlie_salsa::{Db, InternedPath, JarId};

use super::matching::{Declarations, unique};
use super::{class_stub, facade, source_document, top_level_name};

/// The attached source declaration's documentation in the requesting class view.
pub fn library_documentation<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    symbol: &DefKind<'db>,
) -> Option<String> {
    let (owner, member) = match symbol {
        DefKind::Type(owner) => (*owner, None),
        DefKind::Function(m)
        | DefKind::Constructor(m)
        | DefKind::Field(m)
        | DefKind::Property(m) => (m.owner, Some(m.index)),
        _ => return None,
    };
    let copy = vlie_declaration_index::class_copy_in(db, view, owner)?;
    let stub = class_stub(db, copy.jar_index, &copy.class_path)?;
    let entry = db.classpath()?.jars(db).get(copy.jar_index as usize)?;
    let fqn = owner.fqn(db);
    let classes = vlie_library_index::jar_class_index(db, entry.jar_id(db));
    let top = classes.class_path_for(&top_level_name(&fqn)?)?;
    let top = InternedPath::new(db, SmolStr::new(top));
    let source = source_docs(db, entry.jar_id(db), top)?;
    let wanted = match member {
        Some(index) => Some(documented_member(&stub, stub.members.get(index as usize)?)?),
        None => None,
    };
    declaration_doc(&source, &stub, &fqn, wanted)
}

/// Resolve JVM accessors to the property whose metadata names their descriptor.
fn documented_member<'a>(stub: &'a ClassStub, member: &'a MemberStub) -> Option<&'a MemberStub> {
    let Some(KotlinMemberInfo::PropertyPart { property, role }) = &member.kotlin_info else {
        return Some(member);
    };
    let candidates = stub.members.iter().filter_map(|candidate| {
        let KotlinMemberInfo::Property(info) = candidate.kotlin_info.as_ref()? else {
            return None;
        };
        (info.name == *property).then_some((candidate, info))
    });
    let exact = candidates.clone().find(|(_, info)| {
        let signature = match role {
            KotlinPropertyRole::Getter => &info.jvm.getter,
            KotlinPropertyRole::Setter => &info.jvm.setter,
            KotlinPropertyRole::BackingField => &info.jvm.field,
            KotlinPropertyRole::SyntheticAnnotations => &info.jvm.synthetic_method,
            KotlinPropertyRole::Delegate => &info.jvm.delegate_method,
        };
        signature
            .as_ref()
            .is_some_and(|sig| sig.name == member.name && sig.desc == member.jvm_descriptor)
    });
    exact
        .map(|(candidate, _)| candidate)
        .or_else(|| unique(candidates.map(|(candidate, _)| candidate)))
}

/// The comment of the declaration of `wanted`, or of the class `fqn`.
fn declaration_doc(
    source: &SourceDocs,
    stub: &ClassStub,
    fqn: &vlie_salsa::FqName,
    wanted: Option<&MemberStub>,
) -> Option<String> {
    let ast_id = if facade::is_facade(stub) {
        Declarations::of_file(&source.tree, source.language)
            .of(wanted?)?
            .ast_id()
    } else {
        let class = vlie_declaration_index::class_item_for_fqn(&source.tree, fqn)?;
        match wanted {
            Some(member) => Declarations::of_class(class, true, source.language, None)
                .of(member)?
                .ast_id(),
            None => class.ast_id,
        }
    };
    source.docs.get(ast_id.0 as usize)?.clone()
}

#[derive(Debug, PartialEq, Eq)]
struct SourceDocs {
    language: Language,
    tree: ItemTree,
    docs: Box<[Option<String>]>,
}

/// Size the memo of source comments with the other service documentation queries.
pub fn set_memo_capacity(db: &mut dyn Db, cap: usize) {
    source_docs::set_lru_capacity(db, cap);
}

/// The declarations and rendered comments of the file that the document of the
/// top-level class at `class_path` shows, kept so that the hovers of its
/// members read and parse it once.
#[salsa::tracked(lru = 128, returns(clone))]
fn source_docs<'db>(
    db: &'db dyn Db,
    jar: JarId<'db>,
    class_path: InternedPath<'db>,
) -> Option<Arc<SourceDocs>> {
    let jars = db.classpath()?.jars(db);
    let jar_index = jars.iter().position(|entry| entry.jar_id(db) == jar)?;
    let class_path = class_path.path(db);
    let stub = class_stub(db, u32::try_from(jar_index).ok()?, &class_path)?;
    let (document, parsed) = source_document(
        db,
        &jars[jar_index],
        &class_path,
        &stub.fqn,
        &stub,
        super::source_reader(db),
    )?;
    let docs = parsed
        .nodes
        .iter()
        .map(|node| crate::hover::node_documentation(node, document.language))
        .collect();
    Some(Arc::new(SourceDocs {
        language: document.language,
        tree: parsed.tree.clone(),
        docs,
    }))
}
