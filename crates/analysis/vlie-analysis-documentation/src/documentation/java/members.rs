// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The member of a class that a reference names, searched as javac does: in
//! the class, its supertypes and, without a qualifier, the classes around it.

use rustc_hash::FxHashSet;
use vlie_declaration_types::{DeclKind, MemberDeclKind};
use vlie_item_tree::{CONSTRUCTOR_NAME, ClassKind, Name};
use vlie_parse_queries::SyntaxNode;
use vlie_salsa::{DeclOrigin, TypeId};
use vlie_type_model::{Type, TypeKind};

use super::types::{Parameter, Written};
use super::{JavaDocScope, JavaDocTarget, context_of};

/// What a reference can name in a class.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum MemberKind {
    /// A field or an enum constant.
    Field,
    Method,
    Constructor,
}

/// A member a class declares.
pub(super) struct ClassMember {
    /// Its index among the class's members.
    pub(super) index: u32,
    pub(super) kind: MemberKind,
    /// How many parameters it takes.
    pub(super) parameters: usize,
}

/// The state of one walk of a class's supertypes.
struct Search<'db> {
    /// Whether every supertype walked resolved.
    complete: bool,
    seen: FxHashSet<TypeId<'db>>,
}

/// The member whose parameters a written list is read against.
pub(super) struct Declared<'a, 'db> {
    /// The erasure of each parameter by name, `None` when it doesn't resolve.
    pub(super) erased: Vec<Option<String>>,
    /// Whether the parameter at an index, whose erasure the written type's is
    /// a subtype of, takes the written type too.
    pub(super) takes: &'a dyn Fn(usize, &Parameter<'db>) -> bool,
}

/// Whether `node` declares a method or a constructor.
fn is_executable(node: &SyntaxNode) -> bool {
    use vlie_syntax_kind::SyntaxKind::{CONSTRUCTOR_DECL, METHOD_DECL};
    matches!(node.kind(), METHOD_DECL | CONSTRUCTOR_DECL)
}

impl<'db> JavaDocScope<'_, 'db> {
    /// The member `name` of `owner`: a method, or without a parameter list a
    /// field as well. `explicit` when the reference names its class, which
    /// leaves the classes around it out.
    pub(super) fn member(
        &self,
        owner: TypeId<'db>,
        name: &str,
        written: Option<&[Parameter<'db>]>,
        explicit: bool,
    ) -> JavaDocTarget<'db> {
        let db = self.cx.db();
        let constructor =
            !matches!(owner.origin(db), DeclOrigin::Anonymous { .. }) && self.is_named(owner, name);
        let mut search = Search {
            complete: true,
            seen: FxHashSet::default(),
        };
        // javac looks for the parameter types' own erasures first, then for
        // supertypes of them.
        let method = [true, false].into_iter().find_map(|strict| {
            if constructor {
                self.constructor(owner, written, strict)
            } else {
                search.seen.clear();
                self.method(&mut search, owner, name, written, strict, explicit)
            }
        });
        let field = if written.is_none() {
            search.seen.clear();
            self.field(&mut search, owner, name, explicit)
        } else {
            None
        };
        // A field wins over a method, unless the method's class is below the
        // field's.
        let found = match (field, method) {
            (Some(field), Some(method)) => {
                if self.supertypes_of(field.0).0.contains(&method.0) {
                    Some((field, true))
                } else {
                    Some((method, false))
                }
            }
            (Some(field), None) => Some((field, true)),
            (None, Some(method)) => Some((method, false)),
            (None, None) => None,
        };
        match found {
            Some(((owner, index), field)) => JavaDocTarget::Member {
                owner,
                index,
                field,
            },
            // The default constructor, which no member list holds.
            None if constructor
                && written.is_none_or(<[_]>::is_empty)
                && self.has_default_constructor(owner) =>
            {
                JavaDocTarget::Type(owner)
            }
            None if search.complete => JavaDocTarget::Unresolved,
            None => JavaDocTarget::Unknown,
        }
    }

    /// Whether `name` is the simple name of `class`.
    pub(super) fn is_named(&self, class: TypeId<'db>, name: &str) -> bool {
        class
            .fqn(self.cx.db())
            .class_path
            .last()
            .is_some_and(|simple| simple == name)
    }

    /// The fields, methods and constructors that `class` declares under
    /// `name`, in order, a constructor's being [`CONSTRUCTOR_NAME`].
    fn members_named(&self, class: TypeId<'db>, name: &str) -> Vec<ClassMember> {
        let db = self.cx.db();
        if vlie_hir_queries::is_local_or_anonymous(db, class) {
            return self.body_members_named(class, name);
        }
        let decl = self.cx.type_decl(class);
        decl.members_by_name(db, &Name::new(name))
            .iter()
            .filter_map(|member| {
                let (kind, parameters) = match &member.kind {
                    MemberDeclKind::Field { .. } | MemberDeclKind::EnumConstant => {
                        (MemberKind::Field, 0)
                    }
                    MemberDeclKind::Method { params, .. } => (MemberKind::Method, params.len()),
                    MemberDeclKind::Constructor { params, .. } => {
                        (MemberKind::Constructor, params.len())
                    }
                    MemberDeclKind::Property { .. } => return None,
                };
                Some(ClassMember {
                    index: member.member_index,
                    kind,
                    parameters: decl
                        .member_param_count(db, member.member_index)
                        .unwrap_or(parameters),
                })
            })
            .collect()
    }

    fn has_default_constructor(&self, owner: TypeId<'db>) -> bool {
        let db = self.cx.db();
        let has_one = match vlie_hir_queries::local_class_item(db, owner) {
            Some(item) => matches!(item.kind, ClassKind::Class | ClassKind::Enum),
            None => matches!(
                self.cx.type_decl(owner).kind(db),
                DeclKind::Class | DeclKind::Enum
            ),
        };
        has_one && self.members_named(owner, CONSTRUCTOR_NAME).is_empty()
    }

    /// The constructor of `owner` that takes `written`: of several, the one
    /// declared last, which javac meets first.
    fn constructor(
        &self,
        owner: TypeId<'db>,
        written: Option<&[Parameter<'db>]>,
        strict: bool,
    ) -> Option<(TypeId<'db>, u32)> {
        self.members_named(owner, CONSTRUCTOR_NAME)
            .iter()
            .rev()
            .find(|m| self.accepts(owner, m, written, strict))
            .map(|m| (owner, m.index))
    }

    /// The method `name` of `owner`, its supertypes and the classes around
    /// it. javac takes the one declared first without a parameter list, and
    /// else the last that takes the types written.
    fn method(
        &self,
        search: &mut Search<'db>,
        owner: TypeId<'db>,
        name: &str,
        written: Option<&[Parameter<'db>]>,
        strict: bool,
        explicit: bool,
    ) -> Option<(TypeId<'db>, u32)> {
        if !search.seen.insert(owner) {
            return None;
        }
        let named = self.members_named(owner, name);
        let mut taking = named
            .iter()
            .filter(|m| m.kind == MemberKind::Method)
            .filter(|m| self.accepts(owner, m, written, strict))
            .map(|m| m.index);
        let own = match written {
            None => taking.next(),
            Some(_) => taking.next_back(),
        };
        if let Some(index) = own {
            return Some((owner, index));
        }
        for supertype in self.direct_supertypes(search, owner) {
            if let Some(found) = self.method(search, supertype, name, written, strict, explicit) {
                return Some(found);
            }
        }
        if !explicit && let Some(enclosing) = self.enclosing(owner) {
            return self.method(search, enclosing, name, written, strict, explicit);
        }
        None
    }

    fn field(
        &self,
        search: &mut Search<'db>,
        owner: TypeId<'db>,
        name: &str,
        explicit: bool,
    ) -> Option<(TypeId<'db>, u32)> {
        if !search.seen.insert(owner) {
            return None;
        }
        let own = self
            .members_named(owner, name)
            .into_iter()
            .find(|m| m.kind == MemberKind::Field);
        if let Some(field) = own {
            return Some((owner, field.index));
        }
        if !explicit
            && let Some(enclosing) = self.enclosing(owner)
            && let Some(found) = self.field(search, enclosing, name, explicit)
        {
            return Some(found);
        }
        self.direct_supertypes(search, owner)
            .into_iter()
            .find_map(|supertype| self.field(search, supertype, name, explicit))
    }

    /// The class whose body declares `class`, one a body declares included.
    pub(super) fn enclosing(&self, class: TypeId<'db>) -> Option<TypeId<'db>> {
        let db = self.cx.db();
        if vlie_hir_queries::is_local_or_anonymous(db, class) {
            return vlie_inference_bodies::lexically_enclosing_class(db, class);
        }
        vlie_declarations_kotlin::class_and_enclosing(db, class)
            .get(1)
            .copied()
    }

    /// The superclass, then the interfaces, of `owner`. An interface has no
    /// superclass here, as javac searches no member of `Object` through one.
    fn direct_supertypes(&self, search: &mut Search<'db>, owner: TypeId<'db>) -> Vec<TypeId<'db>> {
        let db = self.cx.db();
        let supertypes = vlie_name_resolution::direct_supertypes_in(db, self.cx.view(), owner);
        search.complete &= supertypes.complete;
        let interface = self.is_interface(owner);
        supertypes
            .superclass
            .filter(|_| !interface)
            .into_iter()
            .chain(supertypes.interfaces.iter().copied())
            .collect()
    }

    pub(super) fn is_interface(&self, class: TypeId<'db>) -> bool {
        let db = self.cx.db();
        if vlie_hir_queries::is_local_or_anonymous(db, class) {
            return vlie_hir_queries::local_class_item(db, class).is_some_and(|item| {
                matches!(item.kind, ClassKind::Interface | ClassKind::AnnotationDecl)
            });
        }
        let kind = self.cx.type_decl(class).kind(db);
        kind.is_interface_like() || kind == DeclKind::AnnotationDecl
    }

    /// `owner` and every supertype of it, `Object` included, and whether
    /// each one written resolved.
    pub fn supertypes_of(&self, owner: TypeId<'db>) -> (FxHashSet<TypeId<'db>>, bool) {
        let db = self.cx.db();
        let mut seen = FxHashSet::default();
        let mut complete = true;
        let mut work = vec![owner];
        while let Some(tid) = work.pop() {
            if seen.insert(tid) {
                let direct = vlie_name_resolution::direct_supertypes_in(db, self.cx.view(), tid);
                complete &= direct.complete;
                work.extend(direct.iter());
            }
        }
        (seen, complete)
    }

    /// Whether `member` takes the written parameter types: any when none are
    /// written, and else as [`Self::matches`] tells.
    fn accepts(
        &self,
        owner: TypeId<'db>,
        member: &ClassMember,
        written: Option<&[Parameter<'db>]>,
        strict: bool,
    ) -> bool {
        let Some(written) = written else {
            return true;
        };
        if member.parameters != written.len() {
            return false;
        }
        let db = self.cx.db();
        if vlie_hir_queries::is_local_or_anonymous(db, owner) {
            return self.body_member_accepts(owner, member.index, written, strict);
        }
        let view = self.cx.view();
        let names = vlie_inference_bodies::erased_parameter_names_given(
            db,
            view,
            owner,
            member.index,
            None,
        );
        let erased = match names {
            Some(names) => names.into_vec().into_iter().map(Some).collect(),
            // A type variable of a class around `owner` has no name there.
            None => match self.parameter_types(owner, member.index) {
                Some(types) => types
                    .iter()
                    .map(|ty| vlie_inference_bodies::parameter_erasure_name(db, view, *ty))
                    .collect(),
                None => return true,
            },
        };
        let declared = Declared {
            erased,
            takes: &|index, parameter| self.member_takes(owner, member.index, index, parameter),
        };
        self.matches(written, &declared, strict)
    }

    /// Whether the parameters `declared` take the written types (javac's
    /// `hasParameterTypes`): when `strict` they are the erasures of the
    /// declared ones, and else subtypes of them. A type that doesn't resolve
    /// is any erasure, and leaves the list without subtypes.
    pub(super) fn matches(
        &self,
        written: &[Parameter<'db>],
        declared: &Declared<'_, 'db>,
        strict: bool,
    ) -> bool {
        if written.len() != declared.erased.len()
            || !strict && written.iter().any(|p| p.ty.is_erroneous())
        {
            return false;
        }
        let mut pairs = written.iter().zip(&declared.erased).enumerate();
        pairs.all(|(index, (written, erased))| {
            let Some(erased) = erased else {
                return true;
            };
            if strict {
                self.is_erasure(&written.ty, erased)
            } else {
                self.subtype_of(&written.ty, erased) && (declared.takes)(index, written)
            }
        })
    }

    /// The parameter types `owner` declares for its member `index`, an error
    /// type in one that doesn't resolve.
    fn parameter_types(&self, owner: TypeId<'db>, index: u32) -> Option<Box<[Type<'db>]>> {
        let imports = self.cx.import_map();
        vlie_inference_bodies::clash_parameters(self.cx.db(), &imports, owner, owner, index)
            .map(|parameters| parameters.types)
    }

    /// Whether the parameter at `index` of `owner`'s `member` takes the
    /// written type, whose erasure is a subtype of its own: a type variable
    /// only itself, and a parameterized type one with arguments it contains.
    fn member_takes(
        &self,
        owner: TypeId<'db>,
        member: u32,
        index: usize,
        written: &Parameter<'db>,
    ) -> bool {
        let db = self.cx.db();
        let view = self.cx.view();
        let Some(declared) = self
            .parameter_types(owner, member)
            .and_then(|types| types.get(index).copied())
        else {
            return true;
        };
        let TypeKind::TypeParam {
            owner: declaring,
            index,
        } = declared.kind(db)
        else {
            return self.takes_arguments(written, declared);
        };
        let Written::Variable(variable) = &written.ty else {
            return false;
        };
        let Some(declaration) = &variable.declaration else {
            return false;
        };
        let class = self.class_around(&context_of(declaration));
        let own = vlie_hir_queries::method_type_param_owner_in_view(db, view, owner, member);
        let name = if own == Some(*declaring) {
            if class != Some(owner) || !self.declares(declaration, owner, member) {
                return false;
            }
            vlie_inference_bodies::method_type_param_names(db, view, owner, member)
                .and_then(|names| names.into_iter().nth(usize::from(*index)))
        } else {
            if class != Some(*declaring) || is_executable(declaration) {
                return false;
            }
            vlie_hir_queries::class_type_params(db, view, *declaring)
                .get(usize::from(*index))
                .map(|param| param.name.to_string())
        };
        name.is_some_and(|name| name == variable.name.as_str())
    }

    /// Whether the node `declaration` of `owner`'s body is that of its
    /// member `index`: of its name, and after as many of them.
    fn declares(&self, declaration: &SyntaxNode, owner: TypeId<'db>, index: u32) -> bool {
        use vlie_syntax_kind::SyntaxKind::{CONSTRUCTOR_DECL, METHOD_DECL};
        let name_of = |node: &SyntaxNode| match node.kind() {
            CONSTRUCTOR_DECL => Some(CONSTRUCTOR_NAME.to_owned()),
            METHOD_DECL => vlie_analysis_symbols::navigation::header_name(node)
                .map(|token| token.text().to_owned()),
            _ => None,
        };
        let Some(name) = name_of(declaration) else {
            return false;
        };
        let before = declaration
            .siblings(rowan::Direction::Prev)
            .skip(1)
            .filter(|node| name_of(node).as_deref() == Some(name.as_str()))
            .count();
        self.members_named(owner, &name)
            .iter()
            .filter(|m| m.kind != MemberKind::Field)
            .nth(before)
            .is_some_and(|m| m.index == index)
    }
}
