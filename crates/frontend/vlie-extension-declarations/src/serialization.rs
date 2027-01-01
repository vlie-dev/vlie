// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Declarations contributed by the Kotlin serialization compiler plugin.
//! Keep the parse-only item tree intact and add declarations before member
//! resolution, so normal companion and generic method lookup see them.

use std::sync::Arc;

use smol_str::{SmolStr, format_smolstr};
use vlie_salsa::{Db, DeclOrigin, FileId, SourceFile};

use crate::api_model::FileContext;
use vlie_declaration_index::{
    ClassViewKey, class_copy_named, classpath_type_id_from, declared_nested_type_id_in,
    locate_class_path, navigate_class_item, type_decl_in, visible_types, workspace_type_index,
};
use vlie_declaration_types::{DeclKind, ItemLoc};
use vlie_item_tree::item_tree::{
    Annotation, ClassItem, ClassKind, FunctionItem, Item, ItemTree, MemberItem, Modifiers, Name,
    Nullability, ParamItem, TypeRef, Variance, Visibility,
};
use vlie_item_tree::queries::item_tree;

const SERIALIZABLE: &str = "kotlinx.serialization.Serializable";
const META_SERIALIZABLE: &str = "kotlinx.serialization.MetaSerializable";
const SERIALIZER: &str = "kotlinx.serialization.KSerializer";

/// Kotlin's declaration view, including members implied by serialization.
#[salsa::tracked(returns(ref))]
pub(crate) fn kotlin_declarations(db: &dyn Db, file: SourceFile) -> Arc<ItemTree> {
    let base = item_tree(db, file);
    if !has_any_annotated_class(&base.items) {
        return base.clone();
    }
    let file_id = file.file_id(db);
    let view = ClassViewKey::of_file(db, file_id);
    let check_meta = serialization_runtime_present(db, view);
    let context = FileContext::of_tree(db, view, file.language(db), base);
    let package: Vec<Name> = base
        .package
        .iter()
        .flat_map(|p| p.segments().iter().cloned())
        .collect();
    let mut pending: Vec<_> = base
        .items
        .iter()
        .enumerate()
        .filter_map(|(index, item)| match item {
            Item::Class(class) => Some((
                class.as_ref(),
                ItemLoc::top_level(index as u32),
                package.clone(),
                None,
            )),
            _ => None,
        })
        .collect();
    let mut targets = Vec::new();
    while let Some((class, loc, mut path, precomputed)) = pending.pop() {
        db.unwind_if_revision_cancelled();
        let Some(name) = &class.name else { continue };
        path.push(name.clone());
        let generate = precomputed
            .unwrap_or_else(|| should_generate(db, file_id, &context, class, check_meta));
        let mut companion_serializable = false;
        for (index, member) in class.members.iter().enumerate() {
            let MemberItem::Nested(nested) = member else {
                continue;
            };
            // A companion that is itself serializable owns its serializer,
            // even when its enclosing class is also serializable.
            let nested_precomputed = if generate && nested.kind == ClassKind::CompanionObject {
                let nested_gen = should_generate(db, file_id, &context, nested, check_meta);
                companion_serializable |= nested_gen;
                Some(nested_gen)
            } else {
                None
            };
            pending.push((
                nested.as_ref(),
                loc.clone().nested(index as u32),
                path.clone(),
                nested_precomputed,
            ));
        }
        if generate && !companion_serializable && !already_declares_serializer(&context, class) {
            targets.push((loc, path));
        }
    }
    // Only copy the paths of classes which receive generated declarations.
    let mut tree = base.clone();
    for (loc, path) in targets {
        let Some(class) = class_at_mut(Arc::make_mut(&mut tree), &loc) else {
            continue;
        };
        append_serializer(class, &path);
    }
    tree
}

fn has_any_annotated_class(items: &[Item]) -> bool {
    let mut pending = Vec::new();
    for item in items {
        let Item::Class(class) = item else { continue };
        if !class.annotations.is_empty() {
            return true;
        }
        for member in &class.members {
            if let MemberItem::Nested(nested) = member {
                pending.push(nested.as_ref());
            }
        }
    }
    while let Some(class) = pending.pop() {
        if !class.annotations.is_empty() {
            return true;
        }
        for member in &class.members {
            if let MemberItem::Nested(nested) = member {
                pending.push(nested.as_ref());
            }
        }
    }
    false
}

fn serialization_runtime_present(db: &dyn Db, view: ClassViewKey<'_>) -> bool {
    let index = workspace_type_index(db);
    if !index
        .lookup("kotlinx.serialization", "Serializable")
        .is_empty()
        || !index
            .lookup("kotlinx.serialization", "MetaSerializable")
            .is_empty()
    {
        return true;
    }
    class_copy_named(db, view, SERIALIZABLE).is_some()
        || class_copy_named(db, view, META_SERIALIZABLE).is_some()
}

fn is_kserializer_param(context: &FileContext<'_>, type_ref: &TypeRef) -> bool {
    let TypeRef::Named {
        qualifier, name, ..
    } = type_ref.unannotated()
    else {
        return false;
    };
    let mut written: Vec<_> = qualifier.iter().map(Name::as_str).collect();
    written.push(name.as_str());
    context.qualify(&written).as_deref() == Some(SERIALIZER)
}

fn has_serializer_method(
    context: &FileContext<'_>,
    class: &ClassItem,
    expected_arity: usize,
) -> bool {
    class.members.iter().any(|member| {
        let MemberItem::Method(method) = member else {
            return false;
        };
        method.name.as_str() == "serializer"
            && method.receiver_type.is_none()
            && method.context_params.is_empty()
            && method.params.len() == expected_arity
            && method
                .params
                .iter()
                .all(|param| is_kserializer_param(context, &param.type_ref))
    })
}

fn already_declares_serializer(context: &FileContext<'_>, class: &ClassItem) -> bool {
    if matches!(class.kind, ClassKind::Object | ClassKind::CompanionObject) {
        has_serializer_method(context, class, 0)
    } else {
        let expected_arity = class.type_params.len();
        class
            .members
            .iter()
            .find_map(|member| match member {
                MemberItem::Nested(nested) if nested.kind == ClassKind::CompanionObject => {
                    Some(nested.as_ref())
                }
                _ => None,
            })
            .is_some_and(|companion| has_serializer_method(context, companion, expected_arity))
    }
}

fn class_at_mut<'a>(tree: &'a mut ItemTree, loc: &ItemLoc) -> Option<&'a mut ClassItem> {
    let Item::Class(class) = tree.items.get_mut(loc.top_level as usize)? else {
        return None;
    };
    let mut class = Arc::make_mut(class);
    for &index in &loc.nesting {
        let MemberItem::Nested(nested) = class.members.get_mut(index as usize)? else {
            return None;
        };
        class = Arc::make_mut(nested);
    }
    Some(class)
}

fn annotation_name(context: &FileContext<'_>, annotation: &Annotation) -> Option<SmolStr> {
    let mut written: Vec<_> = annotation
        .qualifier
        .as_deref()
        .unwrap_or_default()
        .iter()
        .map(Name::as_str)
        .collect();
    written.push(annotation.name.as_str());
    context.qualify(&written)
}

fn should_generate(
    db: &dyn Db,
    file: FileId,
    context: &FileContext<'_>,
    class: &ClassItem,
    check_meta: bool,
) -> bool {
    if class.modifiers.contains(Modifiers::INNER) {
        return false;
    }
    let ordinary = matches!(
        class.kind,
        ClassKind::Class | ClassKind::Enum | ClassKind::Object | ClassKind::CompanionObject
    ) || (class.kind == ClassKind::Interface
        && class.modifiers.contains(Modifiers::SEALED));
    if !ordinary && class.kind != ClassKind::Interface {
        return false;
    }
    class.annotations.iter().any(|annotation| {
        let Some(name) = annotation_name(context, annotation) else {
            return false;
        };
        if name == SERIALIZABLE {
            ordinary || !annotation.arguments.is_empty()
        } else {
            ordinary && check_meta && has_meta_serializable(db, file, &name)
        }
    })
}

/// Read an annotation's own declarations without asking for the augmented
/// source view, which would re-enter synthesis for its file.
fn has_meta_serializable(db: &dyn Db, file: FileId, qualified: &str) -> bool {
    let view = ClassViewKey::of_file(db, file);
    let index = workspace_type_index(db);
    let parts: Vec<_> = qualified.split('.').collect();
    for split in (0..parts.len()).rev() {
        let package = parts[..split].join(".");
        let name = parts[split];
        let Some(mut owner) = visible_types(db, file, index.lookup(&package, name))
            .first()
            .copied()
            .or_else(|| classpath_type_id_from(db, file, &package, name))
        else {
            continue;
        };
        match owner.origin(db) {
            DeclOrigin::Source(file) => {
                let Some(source) = db.lookup_file(file) else {
                    return false;
                };
                let tree = item_tree(db, source);
                let path: Vec<_> = parts[split..]
                    .iter()
                    .map(|name| SmolStr::new(*name))
                    .collect();
                let Some(class) =
                    locate_class_path(tree, &path).and_then(|loc| navigate_class_item(tree, &loc))
                else {
                    return false;
                };
                let context = FileContext::of_tree(
                    db,
                    ClassViewKey::of_file(db, file),
                    source.language(db),
                    tree,
                );
                return class.kind == ClassKind::AnnotationDecl
                    && class.annotations.iter().any(|annotation| {
                        annotation_name(&context, annotation).as_deref() == Some(META_SERIALIZABLE)
                    });
            }
            DeclOrigin::Bytecode => {
                for name in &parts[split + 1..] {
                    let Some(nested) = declared_nested_type_id_in(db, view, owner, name) else {
                        return false;
                    };
                    owner = nested;
                }
                let decl = type_decl_in(db, view, owner);
                return decl.kind(db) == DeclKind::AnnotationDecl
                    && decl.annotations(db).iter().any(|annotation| {
                        annotation.name.as_str() == "MetaSerializable"
                            && annotation.qualifier.as_deref().is_some_and(|path| {
                                path.iter()
                                    .map(Name::as_str)
                                    .eq(["kotlinx", "serialization"])
                            })
                    });
            }
            _ => return false,
        }
    }
    false
}

fn named(path: &[Name], args: Box<[TypeRef]>) -> TypeRef {
    let (name, qualifier) = path
        .split_last()
        .expect("invariant: a class path holds at least the class name");
    TypeRef::Named {
        qualifier: qualifier.into(),
        name: name.clone(),
        type_args: args,
        qualifier_args: Box::default(),
        nullable: Nullability::NotNull,
    }
}

fn serializer_type(arg: TypeRef) -> TypeRef {
    let path: Vec<_> = SERIALIZER.split('.').map(Name::new).collect();
    named(&path, Box::new([arg]))
}

fn append_serializer(class: &mut ClassItem, path: &[Name]) {
    let mut type_params = class.type_params.clone();
    for param in &mut type_params {
        // The compiler's serializer getter declares fresh, unbounded parameters.
        param.bounds = Box::default();
        param.variance = Variance::Invariant;
        param.is_reified = false;
    }
    let args: Box<_> = type_params
        .iter()
        .map(|param| named(std::slice::from_ref(&param.name), Box::default()))
        .collect();
    let params = args
        .iter()
        .enumerate()
        .map(|(index, arg)| ParamItem {
            name: Name::new(format_smolstr!("typeSerial{index}")),
            type_ref: serializer_type(arg.clone()),
            has_default: false,
            annotations: Box::default(),
            modifiers: Modifiers(0),
        })
        .collect();
    let method = MemberItem::Method(FunctionItem {
        ast_id: class.ast_id,
        name: Name::new("serializer"),
        visibility: Visibility::Public,
        modifiers: Modifiers::SYNTHETIC | Modifiers::FINAL,
        type_params,
        params,
        return_type: Some(serializer_type(named(path, args))),
        receiver_type: None,
        context_params: Box::default(),
        annotations: Box::default(),
        has_body: false,
        has_expression_body: false,
        has_default_value: false,
        throws: Box::default(),
    });
    if matches!(class.kind, ClassKind::Object | ClassKind::CompanionObject) {
        append_member(class, method);
    } else if let Some(companion) = class.members.iter_mut().find_map(|member| match member {
        MemberItem::Nested(nested) if nested.kind == ClassKind::CompanionObject => Some(nested),
        _ => None,
    }) {
        append_member(Arc::make_mut(companion), method);
    } else {
        // A generated companion has the source location of its class.
        let companion = ClassItem {
            ast_id: class.ast_id,
            name: Some(Name::new("Companion")),
            kind: ClassKind::CompanionObject,
            visibility: Visibility::Public,
            modifiers: Modifiers::COMPANION | Modifiers::SYNTHETIC | Modifiers::FINAL,
            type_params: Box::default(),
            superclass: None,
            interfaces: Box::default(),
            permits: Box::default(),
            delegates: Box::default(),
            record_components: Box::default(),
            members: Box::new([method]),
            annotations: Box::default(),
        };
        append_member(class, MemberItem::Nested(Arc::new(companion)));
    }
}

fn append_member(class: &mut ClassItem, member: MemberItem) {
    let mut members = std::mem::take(&mut class.members).into_vec();
    members.push(member);
    class.members = members.into_boxed_slice();
}

#[cfg(test)]
mod tests {
    use super::*;
    use vlie_salsa::TestDb;

    fn add_serialization_runtime(db: &mut TestDb) {
        db.add_kotlin(
            "package kotlinx.serialization\n\
             annotation class Serializable\n\
             annotation class MetaSerializable\n\
             interface KSerializer<T>\n",
        );
    }

    fn nested_class<'a>(class: &'a ClassItem, name: &str) -> Option<&'a ClassItem> {
        class.members.iter().find_map(|member| match member {
            MemberItem::Nested(nested)
                if nested.name.as_ref().is_some_and(|n| n.as_str() == name) =>
            {
                Some(nested.as_ref())
            }
            _ => None,
        })
    }

    fn serializer_count(class: &ClassItem) -> usize {
        class
            .members
            .iter()
            .filter(
                |member| matches!(member, MemberItem::Method(m) if m.name.as_str() == "serializer"),
            )
            .count()
    }

    #[test]
    fn inner_class_does_not_get_generated_serializer() {
        let mut db = TestDb::new();
        add_serialization_runtime(&mut db);
        let (file, _) = db.add_kotlin(
            "import kotlinx.serialization.Serializable\n\
             class Outer {\n\
                 @Serializable inner class Inner\n\
                 @Serializable class Nested\n\
             }\n",
        );
        db.seal_workspace();

        let tree = kotlin_declarations(db.db(), file);
        let Item::Class(outer) = &tree.items[0] else {
            panic!("expected Outer");
        };
        let inner = nested_class(outer, "Inner").expect("Inner");
        assert!(nested_class(inner, "Companion").is_none());
        assert_eq!(serializer_count(inner), 0);

        let nested = nested_class(outer, "Nested").expect("Nested");
        let companion = nested_class(nested, "Companion").expect("generated Companion");
        assert_eq!(serializer_count(companion), 1);
    }

    #[test]
    fn existing_serializer_is_not_duplicated() {
        let mut db = TestDb::new();
        add_serialization_runtime(&mut db);
        let (file, _) = db.add_kotlin(
            "import kotlinx.serialization.Serializable\n\
             import kotlinx.serialization.KSerializer\n\
             @Serializable class WithCompanion {\n\
                 companion object {\n\
                     fun serializer(): KSerializer<WithCompanion> = TODO()\n\
                 }\n\
             }\n\
             @Serializable object Singleton {\n\
                 fun serializer(): KSerializer<Singleton> = TODO()\n\
             }\n",
        );
        db.seal_workspace();

        let raw = item_tree(db.db(), file);
        let tree = kotlin_declarations(db.db(), file);
        assert!(Arc::ptr_eq(raw, tree));

        let Item::Class(with_companion) = &tree.items[0] else {
            panic!("expected WithCompanion");
        };
        let companion = nested_class(with_companion, "Companion").expect("Companion");
        assert_eq!(serializer_count(companion), 1);

        let Item::Class(singleton) = &tree.items[1] else {
            panic!("expected Singleton");
        };
        assert_eq!(serializer_count(singleton), 1);
    }

    #[test]
    fn unannotated_kotlin_file_shares_raw_tree() {
        let mut db = TestDb::new();
        let (file, _) = db.add_kotlin("class Plain { class Nested; fun f() {} }");
        db.seal_workspace();

        let raw = item_tree(db.db(), file);
        let tree = kotlin_declarations(db.db(), file);
        assert!(Arc::ptr_eq(raw, tree));
    }

    #[test]
    fn unrelated_serializer_overloads_still_synthesize_exact_serializer() {
        let mut db = TestDb::new();
        add_serialization_runtime(&mut db);
        let (file, _) = db.add_kotlin(
            "import kotlinx.serialization.Serializable\n\
             import kotlinx.serialization.KSerializer\n\
             @Serializable class FormatOverload {\n\
                 companion object {\n\
                     fun serializer(format: String): KSerializer<FormatOverload> = TODO()\n\
                 }\n\
             }\n\
             @Serializable class ExtensionOverload {\n\
                 companion object {\n\
                     fun Box<String>.serializer(): KSerializer<ExtensionOverload> = TODO()\n\
                 }\n\
             }\n\
             @Serializable class Box<T> {\n\
                 companion object {\n\
                     fun serializer(tag: String): KSerializer<Box<String>> = TODO()\n\
                 }\n\
             }\n\
             @Serializable class ZeroArgGeneric<T> {\n\
                 companion object {\n\
                     fun serializer(): KSerializer<ZeroArgGeneric<Any>> = TODO()\n\
                 }\n\
             }\n\
             @Serializable class ExactGeneric<T> {\n\
                 companion object {\n\
                     fun <T> serializer(typeSerial0: KSerializer<T>): KSerializer<ExactGeneric<T>> = TODO()\n\
                 }\n\
             }\n",
        );
        db.seal_workspace();

        let tree = kotlin_declarations(db.db(), file);
        let companion_of = |idx: usize| -> &ClassItem {
            let Item::Class(class) = &tree.items[idx] else {
                panic!("expected class at {idx}");
            };
            nested_class(class, "Companion").expect("Companion")
        };

        // Unrelated overloads keep their written method AND receive the synthesized one.
        assert_eq!(serializer_count(companion_of(0)), 2);
        assert_eq!(serializer_count(companion_of(1)), 2);
        assert_eq!(serializer_count(companion_of(2)), 2);
        assert_eq!(serializer_count(companion_of(3)), 2);
        // Exact matching KSerializer signature is not duplicated.
        assert_eq!(serializer_count(companion_of(4)), 1);
    }
}
