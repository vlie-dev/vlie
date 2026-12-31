// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Source-backed class declarations (`SourceTypeDecl`) and their supertype,
//! bound, and deprecation helpers.

use std::sync::Arc;

use vlie_common::FileId;
use vlie_salsa::{Db, DeclOrigin, FqName, TypeId};

use crate::declaration_resolver::{TypeScope, class_named};
use crate::item_tree::{
    Annotation, ClassItem, ClassKind, FileHeader, ItemTree, MemberItem, Modifiers, Name, ParamItem,
    TypeRef, Visibility,
};

use super::item_nav::{compute_fqn, navigate_class_item, navigate_class_item_arc};
use super::kotlin_api::{
    self, KotlinApiAvailability, source_api_availability, source_property_api_availability,
};
use super::kotlin_builtins::kotlin_builtin_type_id;
use super::source_supertypes::{
    expand_alias_in, push_bound_ids, push_bound_var_indices, supertype_type_args_from_refs,
};
use super::{
    BuildMembersToken, CompanionFact, DeclKind, DeclProvider, InlineParamKind, ItemLoc, MemberDecl,
    MemberDeclKind, ParamDecl, SourceLocation, SupertypeTypeArg, TypeDeclKind, TypeParamDecl,
    inline_param_kind,
};

/// A class source declares, holding its own class item and the header its
/// file resolves names through, never the rest of the file: an edit to
/// another class of the file leaves it equal, so `type_decl` backdates and
/// what reads this class keeps its memos (ADR-0862).
///
/// The item still carries file positions, its `FileAstId`s and the ranges of
/// its annotation arguments and initializers, so an edit that shifts them,
/// one above it that adds a declaration or changes the text's length,
/// still makes it unequal.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SourceTypeDecl {
    compilation: Option<crate::CompilationView>,
    pub(super) file: FileId,
    pub(super) header: Arc<FileHeader>,
    pub(super) class: Arc<ClassItem>,
    pub(super) jvm_projection: bool,
    pub(super) item_loc: ItemLoc,
    pub(super) fqn: FqName,
    /// The classes lexically enclosing this one, innermost first.
    pub(super) enclosing: Box<[EnclosingClass]>,
}

/// A class lexically enclosing a source class, as much of it as the inner
/// class's declaration reads.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct EnclosingClass {
    pub(super) fqn: FqName,
    pub(super) kind: ClassKind,
}

impl SourceTypeDecl {
    pub(super) fn view<'db>(&self, db: &'db dyn Db) -> crate::ClassViewKey<'db> {
        self.compilation.as_ref().map_or_else(
            || crate::ClassViewKey::of_file(db, self.header.file),
            |comp| crate::ClassViewKey::of_compilation_view(db, comp.clone()),
        )
    }

    pub(super) fn canonicalize<'db>(&self, db: &'db dyn Db, tid: TypeId<'db>) -> TypeId<'db> {
        let Some(comp) = &self.compilation else {
            return tid;
        };
        crate::canonical_in_view(
            db,
            crate::ClassViewKey::of_compilation_view(db, comp.clone()),
            tid,
        )
    }

    /// The declaration of the class `loc` names in `tree`, or `None` when it
    /// names none.
    pub(super) fn new(header: Arc<FileHeader>, tree: &ItemTree, loc: ItemLoc) -> Option<Self> {
        let class = navigate_class_item_arc(tree, &loc)?.clone();
        let enclosing = (0..loc.nesting.len())
            .rev()
            .filter_map(|depth| {
                let ancestor = ItemLoc {
                    top_level: loc.top_level,
                    nesting: loc.nesting[..depth].into(),
                };
                Some(EnclosingClass {
                    kind: navigate_class_item(tree, &ancestor)?.kind,
                    fqn: compute_fqn(tree.file, tree, &ancestor),
                })
            })
            .collect();
        Some(Self {
            compilation: None,
            file: tree.file,
            fqn: compute_fqn(tree.file, tree, &loc),
            header,
            class,
            jvm_projection: false,
            item_loc: loc,
            enclosing,
        })
    }

    /// The `TypeId`s of every class lexically enclosing this declaration,
    /// innermost first (this declaration's own immediate parent, then its
    /// parent's parent, ... up to the top-level class). Empty for a
    /// top-level declaration.
    ///
    /// The scope of a name the declaration's own clauses write: a member type
    /// of one of them shadows what the file imports (JLS 6.4.1).
    pub(super) fn enclosing_type_ids<'db>(&self, db: &'db dyn Db) -> Vec<TypeId<'db>> {
        self.enclosing
            .iter()
            .filter(|outer| !outer.fqn.class_path.is_empty())
            .map(|outer| TypeId::new(db, DeclOrigin::Source(self.file), outer.fqn.clone()))
            .collect()
    }

    /// The lexical header scope of this declaration, excluding its own
    /// classifiers and including only capturable type parameters.
    fn header_scope<'a, 'db>(
        &self,
        db: &'db dyn Db,
        enclosing: &'a [TypeId<'db>],
        own_parameters: &'a [&'a str],
    ) -> TypeScope<'a, 'db> {
        let owner = TypeId::new(db, DeclOrigin::Source(self.file), self.fqn.clone());
        TypeScope::for_header(db, self.file, owner, enclosing, own_parameters)
    }
}

impl DeclProvider for SourceTypeDecl {
    fn with_compilation(&self, compilation: crate::CompilationView) -> Option<TypeDeclKind> {
        if self.compilation.as_ref() == Some(&compilation) {
            return None;
        }
        // The header and class item remain shared across all readers.
        Some(TypeDeclKind::Source(Self {
            compilation: Some(compilation),
            ..self.clone()
        }))
    }

    fn member_polymorphic_signature(&self, _db: &dyn Db, member_index: u32) -> bool {
        let [owner] = &*self.fqn.class_path else {
            return false;
        };
        let Some(MemberItem::Method(method)) = self.class.members.get(member_index as usize) else {
            return false;
        };
        let is_native = method.modifiers.contains(Modifiers::NATIVE);
        let mut qualifier_strs = smallvec::SmallVec::<[&str; 4]>::new();
        let sole_array_param = is_native
            .then(|| match &*method.params {
                [param] => match param.type_ref.unannotated() {
                    TypeRef::Array { element, .. } => match element.unannotated() {
                        TypeRef::Named {
                            qualifier,
                            name,
                            type_args,
                            ..
                        } if type_args.is_empty() => {
                            if qualifier.is_empty() {
                                (!self.class.type_params.iter().any(|tp| tp.name == *name)
                                    && !method.type_params.iter().any(|tp| tp.name == *name))
                                .then_some(vlie_stubs::ArrayParamElement::Unqualified(
                                    name.as_str(),
                                ))
                            } else {
                                qualifier_strs.extend(qualifier.iter().map(Name::as_str));
                                Some(vlie_stubs::ArrayParamElement::Qualified(
                                    &qualifier_strs,
                                    name.as_str(),
                                ))
                            }
                        }
                        _ => None,
                    },
                    _ => None,
                },
                _ => None,
            })
            .flatten();
        vlie_stubs::is_signature_polymorphic(
            self.fqn.package.as_str(),
            owner.as_str(),
            is_native,
            sole_array_param,
        )
    }

    fn fqn(&self, _db: &dyn Db) -> FqName {
        self.fqn.clone()
    }

    fn deprecation(&self, _db: &dyn Db) -> vlie_stubs::Deprecation {
        source_deprecation(
            &self.class.annotations,
            self.class.modifiers.contains(Modifiers::DEPRECATED_BY_DOC),
        )
    }

    fn deprecated_by_doc(&self, _db: &dyn Db) -> bool {
        self.class.modifiers.contains(Modifiers::DEPRECATED_BY_DOC)
    }

    fn member_deprecation(&self, _db: &dyn Db, member_index: u32) -> vlie_stubs::Deprecation {
        let Some(member) = self.class.members.get(member_index as usize) else {
            return vlie_stubs::Deprecation::None;
        };
        let (annotations, by_doc) = match member {
            MemberItem::Method(m) => (
                &m.annotations,
                m.modifiers.contains(Modifiers::DEPRECATED_BY_DOC),
            ),
            MemberItem::Field(f) => (
                &f.annotations,
                f.modifiers.contains(Modifiers::DEPRECATED_BY_DOC),
            ),
            MemberItem::Constructor(c) => (
                &c.annotations,
                c.modifiers.contains(Modifiers::DEPRECATED_BY_DOC),
            ),
            MemberItem::EnumConstant(e) => (&e.annotations, e.deprecated_by_doc),
            _ => return vlie_stubs::Deprecation::None,
        };
        source_deprecation(annotations, by_doc)
    }

    fn member_param_count(&self, _db: &dyn Db, member_index: u32) -> Option<usize> {
        match self.class.members.get(member_index as usize)? {
            MemberItem::Method(m) => Some(m.params.len()),
            MemberItem::Constructor(c) => Some(c.params.len()),
            _ => None,
        }
    }

    fn member_inline_param_kind(
        &self,
        _db: &dyn Db,
        member_index: u32,
        param_index: usize,
    ) -> Option<InlineParamKind> {
        match self.class.members.get(member_index as usize)? {
            MemberItem::Method(m) => inline_param_kind(m, param_index),
            _ => None,
        }
    }

    fn member_declares_type_params(&self, _db: &dyn Db, member_index: u32) -> bool {
        self.class
            .members
            .get(member_index as usize)
            .is_some_and(|member| match member {
                MemberItem::Method(m) => !m.type_params.is_empty(),
                MemberItem::Constructor(c) => !c.type_params.is_empty(),
                MemberItem::Property(p) => !p.type_params.is_empty(),
                _ => false,
            })
    }

    fn kind(&self, _db: &dyn Db) -> DeclKind {
        if self.class.modifiers.contains(Modifiers::VALUE) {
            return DeclKind::ValueClass;
        }
        if self.class.kind == ClassKind::Interface && self.class.modifiers.contains(Modifiers::FUN)
        {
            return DeclKind::FunInterface;
        }
        self.class.kind.into()
    }

    fn visibility(&self, _db: &dyn Db) -> Visibility {
        self.class.visibility
    }

    fn modifiers(&self, _db: &dyn Db) -> Modifiers {
        self.class.modifiers
    }

    fn is_inner_class(&self, db: &dyn Db) -> bool {
        let Some(outer) = self.enclosing.first() else {
            return false;
        };
        let class_item = &self.class;
        if class_item.kind != ClassKind::Class {
            return false;
        }
        let java = db
            .lookup_file(self.file)
            .is_some_and(|sf| sf.language(db) == vlie_common::Language::Java);
        if !java {
            // A Kotlin nested class is static unless it says `inner`.
            return class_item.modifiers.contains(Modifiers::INNER);
        }
        // A member of an interface is implicitly static (JLS 9.5).
        !class_item.modifiers.contains(Modifiers::STATIC)
            && !matches!(outer.kind, ClassKind::Interface | ClassKind::AnnotationDecl)
    }

    fn type_params(&self, db: &dyn Db) -> Arc<[TypeParamDecl]> {
        let params: Vec<_> = self
            .class
            .type_params
            .iter()
            .map(|tp| TypeParamDecl {
                name: tp.name.clone(),
                bounds: tp.bounds.clone(),
                variance: tp.variance,
                is_reified: tp.is_reified,
                is_only_input_types: crate::has_only_input_types(
                    db,
                    Some(self.file),
                    &tp.annotations,
                ),
            })
            .collect();
        Arc::from(params)
    }

    fn type_param_annotations(&self, _db: &dyn Db, index: usize) -> Box<[Annotation]> {
        self.class
            .type_params
            .get(index)
            .map_or_else(|| Box::new([]) as Box<[_]>, |tp| tp.annotations.clone())
    }

    fn type_param_bounds<'db>(&self, db: &'db dyn Db, index: usize) -> Arc<[TypeId<'db>]> {
        let Some(tp) = self.class.type_params.get(index) else {
            return Arc::from([]);
        };
        let enclosing = self.enclosing_type_ids(db);
        let own: Vec<&str> = self
            .class
            .type_params
            .iter()
            .map(|p| p.name.as_str())
            .collect();
        let scope = self.header_scope(db, &enclosing, &own);
        let mut ids: Vec<TypeId<'db>> = Vec::new();
        for type_ref in tp.bounds.iter() {
            push_bound_ids(db, scope, type_ref, &mut ids);
        }
        ids.into_iter()
            .map(|tid| self.canonicalize(db, tid))
            .collect()
    }

    fn type_param_bound_vars(&self, _db: &dyn Db, index: usize) -> Arc<[u16]> {
        let class_item = &self.class;
        let Some(tp) = class_item.type_params.get(index) else {
            return Arc::from([]);
        };
        // A bound name that matches one of this declaration's own type
        // parameters is a sibling-parameter bound (type parameters shadow outer
        // nominal names), not a nominal type.
        let names: Vec<&str> = class_item
            .type_params
            .iter()
            .map(|p| p.name.as_str())
            .collect();
        let mut out: Vec<u16> = Vec::new();
        for type_ref in tp.bounds.iter() {
            push_bound_var_indices(type_ref, &names, &mut out);
        }
        Arc::from(out)
    }

    fn superclass(&self) -> Option<TypeRef> {
        self.class.superclass.clone()
    }

    fn interfaces(&self) -> Box<[TypeRef]> {
        self.class.interfaces.clone()
    }

    fn supertype_type_args<'db>(
        &self,
        db: &'db dyn Db,
        supertype: TypeId<'db>,
    ) -> Arc<[SupertypeTypeArg<'db>]> {
        let class_item = &self.class;
        let own_param_names: Vec<&str> = class_item
            .type_params
            .iter()
            .map(|tp| tp.name.as_str())
            .collect();
        let enclosing = self.enclosing_type_ids(db);
        let scope = self.header_scope(db, &enclosing, &own_param_names);
        // JLS §8.9 and the Kotlin specification: an `enum E` implicitly
        // extends `Enum<E>` — parameterized by the enum type itself.
        let implicit_enum = || {
            if self.jvm_projection
                || db
                    .lookup_file(self.file)
                    .is_some_and(|sf| sf.language(db) == vlie_common::Language::Java)
            {
                crate::resolve_type_id_from(db, self.file, "java.lang", "Enum")
            } else {
                crate::resolve_type_id_from(db, self.file, "kotlin", "Enum")
                    .or_else(|| kotlin_builtin_type_id(db, "Enum"))
            }
        };
        if class_item.kind == ClassKind::Enum
            && Some(supertype) == implicit_enum().map(|tid| self.canonicalize(db, tid))
        {
            let own = self.canonicalize(
                db,
                TypeId::new(db, DeclOrigin::Source(self.file), self.fqn.clone()),
            );
            return Arc::from([SupertypeTypeArg::Concrete(own, Arc::from([]), None)]);
        }
        let refs = class_item
            .superclass
            .iter()
            .chain(class_item.interfaces.iter());
        for written in refs {
            let aliased = expand_alias_in(db, scope, written);
            let type_ref = aliased.as_ref().unwrap_or(written).unannotated();
            let function = type_ref.function_class();
            let type_ref = function.as_ref().unwrap_or(type_ref);
            let TypeRef::Named { type_args, .. } = type_ref else {
                continue;
            };
            let Some(resolved) = class_named(db, scope, type_ref) else {
                continue;
            };
            if self.canonicalize(db, resolved) != supertype {
                continue;
            }
            return supertype_type_args_from_refs(db, self, scope, type_args);
        }
        Arc::from([])
    }

    fn supertype_enclosing_type_args<'db>(
        &self,
        db: &'db dyn Db,
        supertype: TypeId<'db>,
    ) -> Arc<[Arc<[SupertypeTypeArg<'db>]>]> {
        let enclosing_count = supertype.fqn(db).class_path.len().saturating_sub(1);
        if enclosing_count == 0 {
            return Arc::from([]);
        }
        let class_item = &self.class;
        let own_param_names: Vec<&str> = class_item
            .type_params
            .iter()
            .map(|tp| tp.name.as_str())
            .collect();
        let enclosing = self.enclosing_type_ids(db);
        let scope = self.header_scope(db, &enclosing, &own_param_names);
        let refs = class_item
            .superclass
            .iter()
            .chain(class_item.interfaces.iter());
        for written in refs {
            let aliased = expand_alias_in(db, scope, written);
            let type_ref = aliased.as_ref().unwrap_or(written).unannotated();
            let function = type_ref.function_class();
            let type_ref = function.as_ref().unwrap_or(type_ref);
            let TypeRef::Named {
                qualifier,
                qualifier_args,
                ..
            } = type_ref
            else {
                continue;
            };
            let Some(resolved) = class_named(db, scope, type_ref) else {
                continue;
            };
            if self.canonicalize(db, resolved) != supertype {
                continue;
            }
            if qualifier_args.iter().all(|args| args.is_empty()) {
                return Arc::from([]);
            }
            let levels: Vec<Arc<[SupertypeTypeArg<'db>]>> = (0..enclosing_count)
                .map(|depth| {
                    qualifier
                        .len()
                        .checked_sub(1 + depth)
                        .and_then(|idx| qualifier_args.get(idx))
                        .map(|refs| supertype_type_args_from_refs(db, self, scope, refs))
                        .unwrap_or_else(|| Arc::from([]))
                })
                .collect();
            return Arc::from(levels);
        }
        Arc::from([])
    }

    fn build_members(&self, _db: &dyn Db, _: BuildMembersToken) -> Arc<[MemberDecl]> {
        let class_item = &self.class;
        let mut decls = Vec::new();

        // `member_index` must be the member's actual position in
        // `class_item.members` (an interleaved `Nested`/`TypeAlias` shifts
        // later siblings) — every consumer re-derives a `MemberItem` from a
        // stored `member_index` via `cls.members.get(member_index)`, a raw
        // array index, not a rank among decl-producing kinds.
        for (index, member) in class_item.members.iter().enumerate() {
            let member_index = index as u32;
            match member {
                MemberItem::Method(f) => {
                    decls.push(MemberDecl {
                        name: f.name.clone(),
                        kind: MemberDeclKind::Method {
                            params: source_param_decls(&f.params),
                            receiver_type_index: f.receiver_type.as_ref().map(|_| 0),
                            is_default: f.modifiers.contains(Modifiers::DEFAULT),
                        },
                        visibility: f.visibility,
                        modifiers: f.modifiers,
                        annotations: f.annotations.clone(),
                        member_index,
                        source_location: Some(SourceLocation {
                            file: self.file,
                            ast_id: f.ast_id,
                        }),
                        setter_visibility: None,
                    });
                }
                MemberItem::Field(f) => {
                    decls.push(MemberDecl {
                        name: f.name.clone(),
                        kind: MemberDeclKind::Field {
                            is_const: f.modifiers.contains(Modifiers::CONST),
                        },
                        visibility: f.visibility,
                        modifiers: f.modifiers,
                        annotations: f.annotations.clone(),
                        member_index,
                        source_location: Some(SourceLocation {
                            file: self.file,
                            ast_id: f.ast_id,
                        }),
                        setter_visibility: None,
                    });
                }
                MemberItem::Property(p) => {
                    decls.push(MemberDecl {
                        name: p.name.clone(),
                        kind: MemberDeclKind::Property {
                            is_var: p.is_var,
                            has_custom_getter: p.accessors.iter().any(|a| !a.setter && a.has_body),
                            has_custom_setter: p.accessors.iter().any(|a| a.setter && a.has_body),
                            has_delegate: p.has_delegate,
                            receiver_type_index: p.receiver_type.as_ref().map(|_| 0),
                        },
                        visibility: p.visibility,
                        modifiers: p.modifiers,
                        annotations: p.annotations.clone(),
                        member_index,
                        source_location: Some(SourceLocation {
                            file: self.file,
                            ast_id: p.ast_id,
                        }),
                        setter_visibility: p.setter_visibility,
                    });
                }
                MemberItem::Constructor(c) => {
                    decls.push(MemberDecl {
                        name: Name::new(crate::CONSTRUCTOR_NAME),
                        kind: MemberDeclKind::Constructor {
                            params: source_param_decls(&c.params),
                        },
                        visibility: c.visibility,
                        modifiers: c.modifiers,
                        annotations: c.annotations.clone(),
                        member_index,
                        source_location: Some(SourceLocation {
                            file: self.file,
                            ast_id: c.ast_id,
                        }),
                        setter_visibility: None,
                    });
                }
                MemberItem::EnumConstant(e) => {
                    decls.push(MemberDecl {
                        name: e.name.clone(),
                        kind: MemberDeclKind::EnumConstant,
                        visibility: Visibility::Public,
                        modifiers: Modifiers::STATIC | Modifiers::FINAL,
                        annotations: e.annotations.clone(),
                        member_index,
                        source_location: Some(SourceLocation {
                            file: self.file,
                            ast_id: e.ast_id,
                        }),
                        setter_visibility: None,
                    });
                }
                MemberItem::Nested(_) => {}
                MemberItem::TypeAlias(_) => {}
                // An initializer block declares no member another class can name.
                MemberItem::Initializer(_) => {}
            }
        }

        Arc::from(decls)
    }

    fn nested_types(&self, _db: &dyn Db) -> Arc<[u32]> {
        // Raw indices into this class's `members` array that name a nested type.
        // Consumers turn an index into a `TypeId` by appending the nested name to
        // this type's class-path (see `vlie_def::declared_nested_type_id`).
        let indices: Vec<u32> = self
            .class
            .members
            .iter()
            .enumerate()
            .filter_map(|(i, m)| matches!(m, MemberItem::Nested(_)).then_some(i as u32))
            .collect();
        Arc::from(indices)
    }

    fn companion_object_name(&self, _db: &dyn Db) -> Option<Name> {
        self.class.members.iter().find_map(|m| match m {
            MemberItem::Nested(c) if c.kind == ClassKind::CompanionObject => c.name.clone(),
            _ => None,
        })
    }

    fn companion_fact(&self, db: &dyn Db) -> CompanionFact {
        match self.companion_object_name(db) {
            Some(name) => CompanionFact::Declared(name),
            None => CompanionFact::Absent,
        }
    }

    fn annotations(&self, _db: &dyn Db) -> Arc<[Annotation]> {
        Arc::from(self.class.annotations.clone())
    }

    fn kotlin_api_availability(&self, db: &dyn Db) -> KotlinApiAvailability {
        if !db
            .lookup_file(self.file)
            .is_some_and(|sf| sf.language(db).is_kotlin())
        {
            return KotlinApiAvailability::ALWAYS;
        }
        kotlin_api::source_classifier_api_availability(db, self.file, &self.class.annotations)
    }

    fn member_kotlin_api_availability(
        &self,
        db: &dyn Db,
        member_index: u32,
    ) -> KotlinApiAvailability {
        if !db
            .lookup_file(self.file)
            .is_some_and(|sf| sf.language(db).is_kotlin())
        {
            return KotlinApiAvailability::ALWAYS;
        }
        match self.class.members.get(member_index as usize) {
            Some(MemberItem::Method(f)) => source_api_availability(db, self.file, &f.annotations),
            Some(MemberItem::Constructor(c)) => {
                source_api_availability(db, self.file, &c.annotations)
            }
            Some(MemberItem::Property(p)) => {
                source_property_api_availability(db, self.file, &p.annotations, &p.accessors)
            }
            Some(MemberItem::EnumConstant(ec)) => {
                source_api_availability(db, self.file, &ec.annotations)
            }
            _ => KotlinApiAvailability::ALWAYS,
        }
    }

    fn source_location(&self, _db: &dyn Db) -> Option<SourceLocation> {
        Some(SourceLocation {
            file: self.file,
            ast_id: self.class.ast_id,
        })
    }

    fn origin(&self) -> DeclOrigin {
        DeclOrigin::Source(self.file)
    }
}

/// The parameters of a source method or constructor, as its item declares them.
pub(super) fn source_param_decls(params: &[ParamItem]) -> Box<[ParamDecl]> {
    params
        .iter()
        .map(|p| ParamDecl {
            name: p.name.clone(),
            has_default: p.has_default(),
            is_vararg: p.modifiers.contains(Modifiers::VARARG),
        })
        .collect()
}

/// The deprecation of a source declaration with `annotations`, whose doc
/// comment carries `@deprecated` when `by_doc`: its `@Deprecated`, else the
/// doc comment's, which javac's parser turns into `Flags.DEPRECATED` with no
/// `forRemoval` (`JavacParser.modifiersOpt`).
fn source_deprecation(annotations: &[Annotation], by_doc: bool) -> vlie_stubs::Deprecation {
    match annotation_deprecation(annotations) {
        vlie_stubs::Deprecation::None if by_doc => vlie_stubs::Deprecation::Deprecated,
        found => found,
    }
}

/// How a source declaration's annotations mark it deprecated: `@Deprecated`
/// or `@java.lang.Deprecated`, for removal when its `forRemoval` element is
/// the literal `true` (JLS 9.6.4.6).
fn annotation_deprecation(annotations: &[Annotation]) -> vlie_stubs::Deprecation {
    let Some(deprecated) = annotations.iter().find(|a| {
        a.name.as_str() == "Deprecated"
            && a.qualifier
                .as_deref()
                .is_none_or(|q| q.len() == 2 && q[0].as_str() == "java" && q[1].as_str() == "lang")
    }) else {
        return vlie_stubs::Deprecation::None;
    };
    let for_removal = deprecated.arguments.iter().any(|arg| {
        arg.name
            .as_ref()
            .is_some_and(|n| n.as_str() == "forRemoval")
            && arg.boolean == Some(true)
    });
    if for_removal {
        vlie_stubs::Deprecation::ForRemoval
    } else {
        vlie_stubs::Deprecation::Deprecated
    }
}
