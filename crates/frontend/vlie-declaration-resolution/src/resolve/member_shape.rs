// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Method and Kotlin extension-property signature shapes and JLS 8.4.2
//! parameter erasure keys used by [`super::member_closure`].

use rustc_hash::FxHashMap;
use smol_str::{SmolStr, format_smolstr};
use vlie_salsa::{Db, DeclOrigin, FileId, TypeId};

mod erasure;
mod hierarchy;

use erasure::{boxed_shape_key, erased_key, named_type_params, source_class_scope};
pub use hierarchy::supertypes_of;
pub(super) use hierarchy::{reaches_supertype, supertype_edges_of};

/// How a member shape keys a parameter's class.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) enum ParamKeys {
    /// By the class it names: a source parameter through its declaring
    /// file's import map, a class file's by its binary name (REQ-7933).
    Resolved,
    /// By its simple name, for the static imports `file_import_map` itself
    /// resolves: reading a declaring file's import map there would make the
    /// query depend on itself whenever two files import each other's
    /// members statically.
    Written,
    /// What [`ParamKeys::Written`] becomes for the closure of a class file's
    /// class, whose supertypes are class files too: a class file names each
    /// parameter's class in full, so `a.Arg` and `b.Arg` stay apart without
    /// an import map.
    ClassFile,
}

/// A member's key in a closure walk: its Kotlin context parameters, its
/// optional Kotlin extension receiver type and its erased parameter classes.
///
/// Variable-arity status (`String...` vs `String[]`) is intentionally omitted
/// because both erase to `[java.lang.String` and are override-equivalent under
/// JLS 8.4.2 and 8.4.8.1.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub(super) struct Shape {
    pub(super) context: Vec<SmolStr>,
    pub(super) receiver: Option<SmolStr>,
    pub(super) params: Vec<SmolStr>,
}

impl Shape {
    /// Whether a Kotlin declaration of this shape and a Java one of the shape
    /// `java` declare the same parameters to Kotlin. A Java method has the
    /// context parameters and an extension receiver as its first parameters,
    /// and a Java wrapper is a platform type, which `Int` and `Int?` both
    /// equal.
    pub(super) fn matches_java(&self, java: &Shape) -> bool {
        let kotlin = self.keys();
        let java = java.keys();
        kotlin.clone().count() == java.clone().count()
            && kotlin
                .zip(java)
                .all(|(kotlin, java)| kotlin == java || boxed_shape_key(kotlin.clone()) == *java)
    }

    /// Bucket for cross-language equivalence; the directional match still
    /// distinguishes a Java primitive from a Kotlin nullable primitive.
    pub(super) fn mixed_key(&self) -> Vec<SmolStr> {
        self.keys().cloned().map(boxed_shape_key).collect()
    }

    /// The parameters of the JVM method, in its order.
    fn keys(&self) -> impl Iterator<Item = &SmolStr> + Clone {
        self.context
            .iter()
            .chain(&self.receiver)
            .chain(&self.params)
    }
}

pub(super) type MemberShape = Option<Shape>;

/// The shape keys that stand for type parameters in the members of a class on
/// the walk, from the type arguments of the supertype clauses below it.
#[derive(Clone, Default)]
pub(super) struct Substitution<'db> {
    /// By each type parameter's index in the class.
    own: FxHashMap<u16, SmolStr>,
    /// By each enclosing class and the index of its type parameter.
    enclosing: FxHashMap<(TypeId<'db>, u16), SmolStr>,
}

/// A type parameter of a class around the one a type is written in.
struct EnclosingTypeParam {
    name: SmolStr,
    bounds: Box<[vlie_item_tree::TypeRef]>,
    /// What a supertype clause below gives for it.
    argument: Option<SmolStr>,
}

/// The type parameters in scope where a type is written.
#[derive(Clone, Copy, Default)]
struct TypeParams<'a> {
    method: &'a [(&'a str, &'a [vlie_item_tree::TypeRef])],
    class: &'a [(&'a str, &'a [vlie_item_tree::TypeRef])],
    /// Innermost first.
    enclosing: &'a [EnclosingTypeParam],
}

/// Type parameters by name, each with its bounds.
type NamedTypeParams<'a> = Vec<(&'a str, &'a [vlie_item_tree::TypeRef])>;

/// The shape of the method or Kotlin extension property `m` of `owner`,
/// `None` for any other member.
pub(super) fn member_signature<'db>(
    db: &'db dyn Db,
    from: FileId,
    owner: TypeId<'db>,
    m: &vlie_declaration_types::MemberDecl,
    keys: ParamKeys,
    subst: &Substitution<'db>,
) -> MemberShape {
    if !matches!(
        m.kind,
        vlie_declaration_types::MemberDeclKind::Method { .. }
            | vlie_declaration_types::MemberDeclKind::Property {
                receiver_type_index: Some(_),
                ..
            }
    ) {
        return None;
    }
    member_signature_by_index(db, from, owner, m.member_index, keys, subst)
}

/// Erased signature shape of the method or Kotlin extension property at
/// `member_index` of `owner`, normalizing Kotlin-to-JVM mapped type names
/// so Kotlin overrides match inherited Java declarations. To Java, a Kotlin
/// function has its context parameters and its receiver as its first ones.
pub(super) fn member_signature_by_index<'db>(
    db: &'db dyn Db,
    from: FileId,
    owner: TypeId<'db>,
    member_index: u32,
    keys: ParamKeys,
    subst: &Substitution<'db>,
) -> MemberShape {
    let mut shape = member_shape(db, from, owner, member_index, keys, subst)?;
    if keys != ParamKeys::Written {
        let platform = vlie_declaration_index::ClassViewKey::of_file(db, from).target_platform(db);
        for key in shape
            .context
            .iter_mut()
            .chain(shape.receiver.iter_mut())
            .chain(shape.params.iter_mut())
        {
            let class = key.trim_start_matches('[');
            let mapped = vlie_declaration_types::jvm_mapped_name(class, platform);
            if mapped != class {
                let array_prefix = &key[..key.len() - class.len()];
                *key = format_smolstr!("{array_prefix}{mapped}");
            }
        }
    }
    let java = db
        .lookup_file(from)
        .is_some_and(|source| source.language(db) == vlie_salsa::Language::Java);
    if java {
        let leading = shape.context.drain(..).chain(shape.receiver.take());
        shape.params.splice(0..0, leading);
    }
    Some(shape)
}

/// The shape of a member declared on `owner` (source, local, anonymous, or
/// bytecode).
fn member_shape<'db>(
    db: &'db dyn Db,
    from: FileId,
    owner: TypeId<'db>,
    member_index: u32,
    keys: ParamKeys,
    subst: &Substitution<'db>,
) -> Option<Shape> {
    match owner.origin(db) {
        DeclOrigin::Source(file) => {
            let source_file = db.lookup_file(file)?;
            let tree = vlie_declaration_index::declarations_in(
                db,
                vlie_declaration_index::ClassViewKey::of_file(db, from),
                source_file,
            );
            let cls = vlie_declaration_index::class_item_for_fqn(tree, &owner.fqn(db))?;
            let member = cls.members.get(member_index as usize)?;
            let enclosing = enclosing_type_params(db, from, owner, subst);
            source_member_shape(
                db,
                source_file,
                owner,
                &cls.type_params,
                &enclosing,
                member,
                keys,
                subst,
            )
        }
        DeclOrigin::Local { file, .. } | DeclOrigin::Anonymous { file, .. } => {
            let (members, type_params) = match owner.origin(db) {
                DeclOrigin::Local { .. } => {
                    let class = vlie_hir_queries::local_class_item(db, owner)?;
                    (class.members, class.type_params)
                }
                _ => (
                    vlie_hir_queries::local_or_anon_members(db, owner)?,
                    Box::default(),
                ),
            };
            let enclosing = body_enclosing_params(db, owner);
            source_member_shape(
                db,
                db.lookup_file(file)?,
                owner,
                &type_params,
                &enclosing,
                members.get(member_index as usize)?,
                keys,
                subst,
            )
        }
        _ => bytecode_member_shape(db, from, owner, member_index, keys, subst),
    }
}

/// The type parameters of the classes around `owner` whose members can name
/// them (JLS 6.3, 8.1.3), innermost first, each with its argument in `subst`.
fn enclosing_type_params<'db>(
    db: &'db dyn Db,
    from: FileId,
    owner: TypeId<'db>,
    subst: &Substitution<'db>,
) -> Vec<EnclosingTypeParam> {
    if owner.fqn(db).class_path.len() < 2 {
        return Vec::new();
    }
    source_class_scope(db, owner)
        .windows(2)
        .take_while(|pair| {
            vlie_declaration_index::type_decl_from(db, from, pair[0]).is_inner_class(db)
        })
        .flat_map(|pair| {
            let around = pair[1];
            let params = vlie_declaration_index::type_decl_from(db, from, around).type_params(db);
            (0..)
                .zip(params.iter())
                .map(|(index, param)| EnclosingTypeParam {
                    name: SmolStr::new(param.name.as_str()),
                    bounds: param.bounds.clone(),
                    argument: subst.enclosing.get(&(around, index)).cloned(),
                })
                .collect::<Vec<_>>()
        })
        .collect()
}

/// The type parameters around the local or anonymous class `owner`, innermost
/// first. No supertype clause outside its body names it.
fn body_enclosing_params(db: &dyn Db, owner: TypeId<'_>) -> Vec<EnclosingTypeParam> {
    crate::hierarchy::body_enclosing_type_params(db, owner)
        .into_iter()
        .map(|(name, bounds)| EnclosingTypeParam {
            name,
            bounds,
            argument: None,
        })
        .collect()
}

/// Shared shape builder for source, local, and anonymous class members.
#[expect(
    clippy::too_many_arguments,
    reason = "internal shape builder threading the declaration and its type parameter scopes"
)]
fn source_member_shape<'db>(
    db: &'db dyn Db,
    source_file: vlie_salsa::SourceFile,
    owner: TypeId<'db>,
    class_params: &[vlie_item_tree::TypeParam],
    enclosing: &[EnclosingTypeParam],
    member: &vlie_item_tree::MemberItem,
    keys: ParamKeys,
    subst: &Substitution<'db>,
) -> Option<Shape> {
    let (context, params, receiver, type_params) = match member {
        vlie_item_tree::MemberItem::Method(f) => (
            &*f.context_params,
            &*f.params,
            f.receiver_type.as_ref(),
            &f.type_params,
        ),
        vlie_item_tree::MemberItem::Property(p) if p.receiver_type.is_some() => (
            &*p.context_params,
            &[][..],
            p.receiver_type.as_ref(),
            &p.type_params,
        ),
        _ => return None,
    };
    fn named(params: &[vlie_item_tree::TypeParam]) -> NamedTypeParams<'_> {
        params
            .iter()
            .map(|param| (param.name.as_str(), &*param.bounds))
            .collect()
    }
    let class_params = named(class_params);
    let type_params = TypeParams {
        method: &named(type_params),
        class: &class_params,
        enclosing,
    };
    let key = |tr: &vlie_item_tree::TypeRef| erased_key(db, owner, tr, type_params, keys, subst);
    let is_kotlin = source_file.language(db).is_kotlin();
    Some(Shape {
        context: context.iter().map(|param| key(&param.type_ref)).collect(),
        receiver: receiver.map(key),
        params: params
            .iter()
            .map(|param| {
                let key = key(&param.type_ref);
                // Java `T...` already stores `TypeRef::Array`, while Kotlin
                // `vararg` stores the element `TypeRef` with
                // `Modifiers::VARARG`.
                if is_kotlin && param.modifiers.contains(vlie_item_tree::Modifiers::VARARG) {
                    format_smolstr!("[{key}")
                } else {
                    key
                }
            })
            .collect(),
    })
}

/// The shape of a bytecode-declared method or Kotlin extension property.
///
/// Reads parameter types from `member_param_type_refs` and generic type
/// parameters from the stub signature via `decl.member(db, member_index)` so
/// source overrides and bytecode methods key identically under JLS 8.4.2.
fn bytecode_member_shape<'db>(
    db: &'db dyn Db,
    from: FileId,
    owner: TypeId<'db>,
    member_index: u32,
    keys: ParamKeys,
    subst: &Substitution<'db>,
) -> Option<Shape> {
    let decl = vlie_declaration_index::type_decl_from(db, from, owner);
    let member = decl.member(db, member_index)?;
    let is_property = matches!(
        member.kind,
        vlie_declaration_types::MemberDeclKind::Property { .. }
    );
    let param_refs = decl.member_param_type_refs(db, member_index);
    let class_decls = decl.type_params(db);
    let method_decls = decl
        .member_generic_signature(db, member_index)
        .unwrap_or_default();
    let class_params = named_type_params(&class_decls);
    let enclosing = enclosing_type_params(db, from, owner, subst);
    let type_params = TypeParams {
        method: &named_type_params(&method_decls),
        class: &class_params,
        enclosing: &enclosing,
    };
    let key = |tr: &vlie_item_tree::TypeRef| erased_key(db, owner, tr, type_params, keys, subst);
    let context = decl.kotlin_context_parameter_types(member_index).len();
    let receiver = decl.kotlin_receiver_type(member_index);
    let (context_params, value_params) = if is_property {
        (&[][..], &[][..])
    } else {
        (
            param_refs.get(..context).unwrap_or_default(),
            param_refs
                .get(context + usize::from(receiver.is_some())..)
                .unwrap_or_default(),
        )
    };
    Some(Shape {
        context: context_params.iter().map(key).collect(),
        receiver: receiver.as_ref().map(key),
        params: value_params.iter().map(key).collect(),
    })
}

/// Whether a method is callable by Kotlin operator convention, including
/// a Java method or a Kotlin override of an operator. The same erased
/// signature and composed supertype arguments as member closure identify
/// the overridden declaration.
pub fn member_is_operator<'db>(
    db: &'db dyn Db,
    from: FileId,
    owner: TypeId<'db>,
    member_index: u32,
) -> bool {
    use vlie_item_tree::Modifiers;
    let view = vlie_declaration_index::ClassViewKey::of_file(db, from);
    let language = |class| vlie_declaration_index::declaring_language(db, view, class);
    let declaration = vlie_declaration_index::type_decl_from(db, from, owner);
    let Some(member) = declaration.member(db, member_index) else {
        return false;
    };
    if !matches!(
        member.kind,
        vlie_declaration_types::MemberDeclKind::Method { .. }
    ) {
        return false;
    }
    if member.modifiers.contains(Modifiers::OPERATOR)
        || language(owner) == Some(vlie_salsa::Language::Java)
    {
        return true;
    }
    if !member.modifiers.contains(Modifiers::OVERRIDE) {
        return false;
    }
    let empty = Substitution::default();
    let keys = ParamKeys::Resolved;
    let Some(shape) = member_signature_by_index(db, from, owner, member_index, keys, &empty) else {
        return false;
    };
    let mut pending = supertype_edges_of(db, from, owner, keys, &empty);
    let mut seen = rustc_hash::FxHashSet::from_iter([owner]);
    while let Some((class, subst)) = pending.pop() {
        if !seen.insert(class) {
            continue;
        }
        let decl = vlie_declaration_index::type_decl_from(db, from, class);
        let java = language(class) == Some(vlie_salsa::Language::Java);
        if decl
            .members_by_name(db, &member.name)
            .iter()
            .any(|candidate| {
                matches!(
                    candidate.kind,
                    vlie_declaration_types::MemberDeclKind::Method { .. }
                ) && !candidate.modifiers.contains(Modifiers::STATIC)
                    && candidate.visibility != vlie_item_tree::Visibility::Private
                    && (java || candidate.modifiers.contains(Modifiers::OPERATOR))
                    && member_signature(db, from, class, candidate, keys, &subst)
                        .is_some_and(|base| shape == base || (java && shape.matches_java(&base)))
            })
        {
            return true;
        }
        pending.extend(supertype_edges_of(db, from, class, keys, &subst));
    }
    false
}

/// Whether `tid` is an interface or annotation declaration, including local
/// interfaces declared inside a body.
pub fn is_interface_type<'db>(db: &'db dyn Db, tid: TypeId<'db>) -> bool {
    if matches!(tid.origin(db), DeclOrigin::Local { .. }) {
        return vlie_hir_queries::local_class_item(db, tid).is_some_and(|class| {
            matches!(
                class.kind,
                vlie_item_tree::ClassKind::Interface | vlie_item_tree::ClassKind::AnnotationDecl
            )
        });
    }
    matches!(
        vlie_declaration_index::type_decl(db, tid).kind(db),
        vlie_declaration_types::DeclKind::Interface
            | vlie_declaration_types::DeclKind::FunInterface
            | vlie_declaration_types::DeclKind::AnnotationDecl
    )
}

/// A member's visibility and modifiers, and whether it is a method.
pub(super) type MemberFlags = (vlie_item_tree::Visibility, vlie_item_tree::Modifiers, bool);

/// Visibility, modifiers, and method flag of member `member_index` on `tid`
/// for closure inheritance checks, handling both `type_decl` and body-local
/// declarations uniformly.
pub(super) fn closure_member_flags<'db>(
    db: &'db dyn Db,
    from_file: FileId,
    tid: TypeId<'db>,
    member_index: u32,
) -> Option<MemberFlags> {
    if matches!(
        tid.origin(db),
        DeclOrigin::Local { .. } | DeclOrigin::Anonymous { .. }
    ) {
        let members = vlie_hir_queries::local_or_anon_members(db, tid)?;
        return match members.get(member_index as usize)? {
            vlie_item_tree::MemberItem::Method(f) => Some((f.visibility, f.modifiers, true)),
            vlie_item_tree::MemberItem::Field(f) => Some((f.visibility, f.modifiers, false)),
            vlie_item_tree::MemberItem::Property(p) => Some((p.visibility, p.modifiers, false)),
            vlie_item_tree::MemberItem::EnumConstant(_) => Some((
                vlie_item_tree::Visibility::Public,
                vlie_item_tree::Modifiers::STATIC | vlie_item_tree::Modifiers::FINAL,
                false,
            )),
            _ => None,
        };
    }
    let m = vlie_declaration_index::type_decl_from(db, from_file, tid).member(db, member_index)?;
    let is_method = matches!(
        m.kind,
        vlie_declaration_types::MemberDeclKind::Method { .. }
    );
    Some((m.visibility, m.modifiers, is_method))
}
