// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::io::Read as _;
use std::sync::Arc;

use rustc_hash::FxHashMap;
use smol_str::SmolStr;
use vlie_common::Language;
use vlie_def::{ClassViewKey, FileAstId, Item, ItemTree, MemberItem, TypeRef};
use vlie_hir::DefKind;
use vlie_salsa::{Db, InternedPath, JarId};
use vlie_stubs::{
    ClassStub, KotlinClassifier, KotlinMemberInfo, KotlinPropertyRole, KotlinType, MemberKind,
    MemberStub,
};

use vlie_stubs::kotlin_model::KotlinValueParameter;

use super::{
    LibraryDocument, Parsed, SourceLayout, attached_sources, class_stub, matching_callable,
};

/// The attached source declaration's documentation in the requesting class view.
pub(crate) fn library_documentation<'db>(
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
    let copy = vlie_def::class_copy_in(db, view, owner)?;
    let stub = class_stub(db, copy.jar_index, &copy.class_path)?;
    let entry = db.classpath()?.jars(db).get(copy.jar_index as usize)?;
    let (_, layout) = attached_sources(entry)?;
    let fqn = owner.fqn(db);
    let package = fqn.package.replace('.', "/");
    let top = fqn.class_path.first()?;
    let fallback = format!(
        "{top}.{}",
        if stub.kotlin_info.is_some() {
            "kt"
        } else {
            "java"
        }
    );
    let file = stub.source_file.as_deref().unwrap_or(&fallback);
    if file.contains(['/', '\\', '\0']) || !(file.ends_with(".java") || file.ends_with(".kt")) {
        return None;
    }
    let relative = if package.is_empty() {
        file.to_owned()
    } else {
        format!("{package}/{file}")
    };
    let path = match layout {
        SourceLayout::Packages => relative.clone(),
        SourceLayout::Modules => {
            let class_path = copy.class_path.as_str();
            let module = if vlie_stubs::is_ct_sym_path(&entry.path) {
                class_path.split('/').nth(1)
            } else {
                class_path
                    .strip_prefix('/')
                    .and_then(|path| path.split('/').next())
            };
            module.map_or(relative.clone(), |module| format!("{module}/{relative}"))
        }
    };
    let jar = entry.jar_id(db);
    let wanted = match member {
        Some(index) => Some(documented_member(&stub, stub.members.get(index as usize)?)?),
        None => None,
    };
    let lookup = |name: &str| {
        let source = source_docs(db, jar, InternedPath::new(db, SmolStr::new(name)))?;
        if source.package != fqn.package {
            return None;
        }
        declaration_doc(&source, &stub, &fqn, wanted)
    };
    for direct in [&path, &relative] {
        if let Some(doc) = lookup(direct) {
            return doc;
        }
        if path == relative {
            break;
        }
    }
    let entries = source_entries(db, jar)?;
    let mut matches = entries
        .get(file)?
        .iter()
        .filter(|name| name.as_str() != path && name.as_str() != relative)
        .filter_map(|name| lookup(name));
    let doc = matches.next()?;
    matches.next().is_none().then_some(doc).flatten()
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

/// The outer option identifies a declaration, even if it has no comment.
fn declaration_doc(
    source: &SourceDocs,
    stub: &ClassStub,
    fqn: &vlie_salsa::FqName,
    wanted: Option<&MemberStub>,
) -> Option<Option<String>> {
    let ast_id = if stub
        .kotlin_info
        .as_ref()
        .is_some_and(|info| info.is_file_facade)
    {
        let members: Vec<_> = source
            .tree
            .items
            .iter()
            .filter_map(|item| match item {
                Item::Function(f) => Some(MemberItem::Method(f.clone())),
                Item::Property(p) => Some(MemberItem::Property(p.clone())),
                _ => None,
            })
            .collect();
        member_id(&members, &[], wanted?, None, source.language)?
    } else {
        let class = vlie_def::class_item_for_fqn(&source.tree, fqn)?;
        match wanted {
            Some(member) => member_id(
                &class.members,
                &class.type_params,
                member,
                None,
                source.language,
            )?,
            None => class.ast_id,
        }
    };
    source.docs.get(ast_id.0 as usize).cloned()
}

/// Match against source metadata or the JVM representation emitted by the renderer.
pub(super) fn member_id(
    items: &[MemberItem],
    params: &[vlie_def::TypeParam],
    member: &MemberStub,
    rendered: Option<Language>,
    language: Language,
) -> Option<FileAstId> {
    if rendered != Some(Language::Java) {
        let exact = rendered == Some(Language::Kotlin);
        match &member.kotlin_info {
            Some(KotlinMemberInfo::Function(function)) => {
                return unique(items.iter().filter_map(|item| match item {
                    MemberItem::Method(f)
                        if f.name.as_str() == function.name.as_str()
                            && kotlin_parameters_match(
                                &f.params,
                                &function.value_parameters,
                                exact,
                            )
                            && receiver_matches(
                                f.receiver_type.as_ref(),
                                function.receiver.as_ref(),
                                exact,
                            ) =>
                    {
                        Some(f.ast_id)
                    }
                    _ => None,
                }));
            }
            Some(KotlinMemberInfo::Constructor(constructor)) => {
                return unique(items.iter().filter_map(|item| match item {
                    MemberItem::Constructor(c)
                        if kotlin_parameters_match(
                            &c.params,
                            &constructor.value_parameters,
                            exact,
                        ) =>
                    {
                        Some(c.ast_id)
                    }
                    _ => None,
                }));
            }
            Some(KotlinMemberInfo::Property(property)) => {
                return unique(items.iter().filter_map(|item| match item {
                    MemberItem::Property(p)
                        if p.name.as_str() == property.name.as_str()
                            && receiver_matches(
                                p.receiver_type.as_ref(),
                                property.receiver.as_ref(),
                                exact,
                            ) =>
                    {
                        Some(p.ast_id)
                    }
                    _ => None,
                }));
            }
            _ => {}
        }
    }
    if matches!(
        member.kind,
        MemberKind::Method { .. } | MemberKind::Constructor { .. }
    ) {
        return matching_callable(items, params, member, rendered, language).map(|(id, _, _)| id);
    }
    let matches = items.iter().filter_map(|item| match (item, &member.kind) {
        (MemberItem::Field(f), MemberKind::Field { .. })
            if f.name.as_str() == member.name.as_str() =>
        {
            Some(f.ast_id)
        }
        (MemberItem::EnumConstant(e), MemberKind::EnumConstant)
            if e.name.as_str() == member.name.as_str() =>
        {
            Some(e.ast_id)
        }
        (MemberItem::Property(p), MemberKind::Property { .. })
            if p.name.as_str() == member.name.as_str() =>
        {
            Some(p.ast_id)
        }
        _ => None,
    });
    unique(matches)
}

fn unique<T>(mut matches: impl Iterator<Item = T>) -> Option<T> {
    let first = matches.next()?;
    matches.next().is_none().then_some(first)
}

fn receiver_matches(written: Option<&TypeRef>, metadata: Option<&KotlinType>, exact: bool) -> bool {
    match (written, metadata) {
        (Some(written), Some(ty)) => declaration_type_matches(written, ty, exact),
        (None, None) => true,
        _ => false,
    }
}

fn kotlin_parameters_match(
    written: &[vlie_def::ParamItem],
    metadata: &[KotlinValueParameter],
    exact: bool,
) -> bool {
    written.len() == metadata.len()
        && written.iter().zip(metadata).all(|(param, meta)| {
            param.name.as_str() == meta.name.as_str()
                && declaration_type_matches(
                    &param.type_ref,
                    meta.vararg_element_type.as_ref().unwrap_or(&meta.ty),
                    exact,
                )
        })
}

fn declaration_type_matches(written: &TypeRef, metadata: &KotlinType, exact: bool) -> bool {
    if exact {
        let decoded = vlie_def::kotlin_metadata_type_ref(metadata);
        crate::render::source_type_text(written, true)
            == crate::render::source_type_text(&decoded, true)
    } else {
        kotlin_type_matches(written, metadata)
    }
}

fn kotlin_type_matches(written: &TypeRef, metadata: &KotlinType) -> bool {
    let written = written.unannotated();
    let written = match written {
        TypeRef::DefinitelyNonNull(inner) => inner.unannotated(),
        other => other,
    };
    let function_class = written.function_class();
    let written = function_class.as_ref().unwrap_or(written);
    let name = match written {
        TypeRef::Primitive(_) => crate::render::type_ref_text(written, true),
        _ => super::source_type_name(written),
    };
    [Some(metadata), metadata.abbreviation.as_deref()]
        .into_iter()
        .flatten()
        .any(|ty| {
            let classifier = match &ty.classifier {
                KotlinClassifier::Class(name) | KotlinClassifier::TypeAlias(name) => {
                    name.rsplit(['.', '$']).next().unwrap_or(name)
                }
                KotlinClassifier::TypeParameter { name, .. } => name.as_str(),
                KotlinClassifier::Unresolved => return false,
            };
            name == classifier || (ty.suspend && suspend_function_matches(&name, classifier, ty))
        })
}

/// Kotlin metadata denotes suspend functions as FunctionN with one additional
/// continuation argument, while the written suspend function class omits it.
fn suspend_function_matches(written: &str, classifier: &str, ty: &KotlinType) -> bool {
    let Some(arity) = written
        .strip_prefix("SuspendFunction")
        .and_then(|n| n.parse::<usize>().ok())
    else {
        return false;
    };
    let Some(encoded) = classifier
        .strip_prefix("Function")
        .and_then(|n| n.parse::<usize>().ok())
    else {
        return false;
    };
    let continuation = ty.arguments.iter().rev().nth(1).is_some_and(|argument| {
        matches!(argument, vlie_stubs::KotlinTypeProjection::Type { ty, .. } if ty.class_name() == Some("kotlin.coroutines.Continuation"))
    });
    if continuation {
        arity.checked_add(1) == Some(encoded)
    } else {
        arity == encoded
    }
}

#[derive(Debug, PartialEq, Eq)]
struct SourceDocs {
    language: Language,
    package: SmolStr,
    tree: ItemTree,
    docs: Box<[Option<String>]>,
}

/// Size the source-entry memo with the other service documentation queries.
pub(crate) fn set_memo_capacity(db: &mut dyn Db, cap: usize) {
    source_docs::set_lru_capacity(db, cap);
    source_entries::set_lru_capacity(db, cap);
}

/// Index source entries by basename when a source root differs from its package.
#[salsa::tracked(lru = 128, returns(clone))]
fn source_entries<'db>(
    db: &'db dyn Db,
    jar: JarId<'db>,
) -> Option<Arc<FxHashMap<SmolStr, Vec<SmolStr>>>> {
    let classpath = db.classpath()?;
    let entry = classpath
        .jars(db)
        .iter()
        .find(|entry| entry.jar_id(db) == jar)?;
    let (archive, _) = attached_sources(entry)?;
    let zip = zip::ZipArchive::new(std::fs::File::open(archive).ok()?).ok()?;
    let mut entries = FxHashMap::<SmolStr, Vec<SmolStr>>::default();
    for name in zip.file_names().filter_map(Result::ok) {
        let basename = name.rsplit('/').next()?;
        if basename.ends_with(".kt") || basename.ends_with(".java") {
            entries
                .entry(basename.into())
                .or_default()
                .push(name.into());
        }
    }
    for paths in entries.values_mut() {
        paths.sort_unstable();
    }
    Some(Arc::new(entries))
}

/// Cache the declaration tree and rendered comments by source archive entry.
#[salsa::tracked(lru = 128, returns(clone))]
fn source_docs<'db>(
    db: &'db dyn Db,
    jar: JarId<'db>,
    path: InternedPath<'db>,
) -> Option<Arc<SourceDocs>> {
    let classpath = db.classpath()?;
    let entry = classpath
        .jars(db)
        .iter()
        .find(|entry| entry.jar_id(db) == jar)?;
    let (archive, _) = attached_sources(entry)?;
    let name = path.path(db);
    let mut zip = zip::ZipArchive::new(std::fs::File::open(archive).ok()?).ok()?;
    let mut text = String::new();
    zip.by_name(name.as_str())
        .ok()?
        .read_to_string(&mut text)
        .ok()?;
    let document = LibraryDocument {
        archive: String::new(),
        binary_name: name.to_string(),
        language: if name.ends_with(".kt") {
            Language::Kotlin
        } else {
            Language::Java
        },
        text: text.into(),
        from_source: true,
    };
    let parsed = Parsed::of(&document);
    let docs = parsed
        .nodes
        .iter()
        .map(|node| crate::hover::node_documentation(node, document.language))
        .collect();
    Some(Arc::new(SourceDocs {
        language: document.language,
        package: parsed.package(),
        tree: parsed.tree,
        docs,
    }))
}

#[cfg(test)]
mod tests;
