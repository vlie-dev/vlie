// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! A type a reference writes: what it names where the reference stands, its
//! erasure, and whether a parameter takes it.

use rowan::TextRange;
use rustc_hash::FxHashSet;
use smol_str::SmolStr;
use vlie_analysis_symbols::navigation::is_type_declaration;
use vlie_item_tree::{Name, PrimitiveType, TypeParam, TypeRef};
use vlie_parse_queries::SyntaxNode;
use vlie_parse_queries::parser::parse_java_type;
use vlie_salsa::TypeId;
use vlie_type_model::{Nullability, Type, TypeKind};

use super::body::is_anonymous;
use super::{JavaDocScope, context_of};

/// A written type, resolved.
#[derive(Clone)]
pub(super) enum Written<'db> {
    Primitive(PrimitiveType),
    Class(TypeId<'db>),
    /// A class written with type arguments, its own or those of a class
    /// around it, which makes it another type than the class's erasure.
    Parameterized(TypeId<'db>),
    Variable(Variable<'db>),
    Array(Box<Written<'db>>),
    /// A class that resolves, with a type argument that doesn't.
    UnresolvedArgument,
    Unresolved,
}

impl<'db> Written<'db> {
    /// The class it names, if it names one.
    pub(super) fn class(&self) -> Option<TypeId<'db>> {
        match self {
            Written::Class(class) | Written::Parameterized(class) => Some(*class),
            _ => None,
        }
    }

    /// The type below its array dimensions.
    pub(super) fn element(&self) -> &Self {
        let mut element = self;
        while let Written::Array(inner) = element {
            element = inner;
        }
        element
    }

    /// Whether a name in it resolves to nothing, which makes the type
    /// erroneous to javac.
    pub(super) fn is_erroneous(&self) -> bool {
        matches!(
            self.element(),
            Written::Unresolved | Written::UnresolvedArgument
        )
    }
}

/// A type variable a reference writes.
#[derive(Clone)]
pub(super) struct Variable<'db> {
    pub(super) name: SmolStr,
    /// The declaration whose type parameter it is.
    pub(super) declaration: Option<SyntaxNode>,
    /// The classes of its bounds, those of a variable that bounds it in its
    /// place; none when one doesn't resolve or the bounds run in a cycle.
    pub(super) bounds: Vec<TypeId<'db>>,
}

/// A parameter type a reference writes, as written and resolved.
pub(super) struct Parameter<'db> {
    pub(super) written: Option<TypeRef>,
    pub(super) ty: Written<'db>,
}

/// The type `written` spells.
fn type_ref_of(written: &str) -> Option<TypeRef> {
    let parse = parse_java_type(written);
    let root = SyntaxNode::new_root(parse.green().clone());
    root.children()
        .next()
        .map(|ty| vlie_item_tree::java_type_ref(&ty))
}

/// Whether `sup` names a primitive type wider than `sub`, as `long` is than
/// `int` (JLS 4.10.1).
fn primitive_widens(sub: PrimitiveType, sup: &str) -> bool {
    use PrimitiveType as P;
    let wider: &[P] = match sub {
        P::Byte => &[P::Short, P::Int, P::Long, P::Float, P::Double],
        P::Short | P::Char => &[P::Int, P::Long, P::Float, P::Double],
        P::Int => &[P::Long, P::Float, P::Double],
        P::Long => &[P::Float, P::Double],
        P::Float => &[P::Double],
        P::Double | P::Boolean | P::Void => &[],
    };
    wider.iter().any(|p| format!("{p:?}") == sup)
}

impl<'db> JavaDocScope<'_, 'db> {
    /// The parameter type a reference writes as `text`, `...` read as `[]`
    /// as javac reads it.
    pub(super) fn parameter(&self, text: &str) -> Parameter<'db> {
        let written = type_ref_of(&text.replace("...", "[]"));
        Parameter {
            ty: written
                .as_ref()
                .map_or(Written::Unresolved, |t| self.written(t)),
            written,
        }
    }

    /// The type a reference writes as `text`.
    pub(super) fn written_text(&self, text: &str) -> Written<'db> {
        type_ref_of(text).map_or(Written::Unresolved, |t| self.written(&t))
    }

    /// The type `ty` names where the comment stands.
    pub(super) fn written(&self, ty: &TypeRef) -> Written<'db> {
        self.written_at(&self.context, ty)
    }

    /// [`Self::written`] for a type written at `at`.
    pub(super) fn written_at(&self, at: &SyntaxNode, ty: &TypeRef) -> Written<'db> {
        match ty.unannotated() {
            TypeRef::Primitive(p) => Written::Primitive(*p),
            TypeRef::Array { element, .. } => {
                Written::Array(Box::new(self.written_at(at, element)))
            }
            TypeRef::Named {
                qualifier,
                name,
                type_args,
                qualifier_args,
                ..
            } => {
                if qualifier.is_empty() && self.cx.names_type_variable(at, name.as_str()) {
                    if is_hidden(at, name.as_str()) {
                        return Written::Unresolved;
                    }
                    return Written::Variable(Variable {
                        name: SmolStr::new(name.as_str()),
                        declaration: declaring(at, name.as_str()).map(|(node, _)| node),
                        bounds: self
                            .bounds(at, name.as_str(), &mut FxHashSet::default())
                            .unwrap_or_default(),
                    });
                }
                let names: Vec<&Name> = qualifier.iter().chain(std::iter::once(name)).collect();
                let Some(class) = self.class_named(at, &names) else {
                    return Written::Unresolved;
                };
                self.with_arguments(at, class, &names, qualifier_args, type_args)
            }
            _ => Written::Unresolved,
        }
    }

    /// The class that `names`, a qualified name or a simple one, names at
    /// `at`, `None` when a static declaration hides the first of them.
    fn class_named(&self, at: &SyntaxNode, names: &[&Name]) -> Option<TypeId<'db>> {
        let (&head, members) = names.split_first()?;
        let declared = self.body_type_named(at, head);
        if declared.is_none()
            && self.cx.names_type_variable(at, head.as_str())
            && is_hidden(at, head.as_str())
        {
            return None;
        }
        let in_scope = declared.or_else(|| {
            let head = TypeRef::named([], head.clone());
            self.cx.resolve_type_ref_at(at, &head)
        });
        if in_scope.is_some_and(|class| self.is_hidden_class(at, head.as_str(), class)) {
            return None;
        }
        if let Some(class) = declared {
            return self.member_of(class, members.iter().copied());
        }
        let (&name, qualifier) = names.split_last()?;
        let qualifier: Vec<Name> = qualifier.iter().map(|&name| name.clone()).collect();
        self.cx
            .resolve_type_ref_at(at, &TypeRef::named(qualifier, name.clone()))
    }

    /// The class that `names` lead to from `class`, each a member of the one
    /// before it.
    fn member_of<'n>(
        &self,
        class: TypeId<'db>,
        mut names: impl Iterator<Item = &'n Name>,
    ) -> Option<TypeId<'db>> {
        names.try_fold(class, |class, name| self.member_type(class, name.as_str()))
    }

    /// The class of the unnamed package that the qualifier `text` writes
    /// without type arguments. It is the full name of that class, which javac
    /// looks up where nothing in scope has the name.
    pub(super) fn of_unnamed_package(&self, text: &str) -> Option<TypeId<'db>> {
        if text.contains('<') {
            return None;
        }
        let Some(TypeRef::Named {
            qualifier, name, ..
        }) = type_ref_of(text)
        else {
            return None;
        };
        let mut names = qualifier.iter().chain([&name]);
        let head = names.next()?;
        let (db, view) = (self.cx.db(), self.cx.view());
        let class = vlie_declaration_index::resolve_type_id_in_view(db, view, "", head.as_str())?;
        self.member_of(class, names)
    }

    /// Whether a static declaration stands between `at` and the class that
    /// gives `class` as its member `name`, which hides an inner class of a
    /// generic class as it does a type variable: the inner class is one of
    /// an instance that the static declaration doesn't have.
    fn is_hidden_class(&self, at: &SyntaxNode, name: &str, class: TypeId<'db>) -> bool {
        if !self.is_inner(class) || !self.enclosing(class).is_some_and(|c| self.is_generic(c)) {
            return false;
        }
        let mut hidden = false;
        for around in at.ancestors().skip(1) {
            let declares = is_type_declaration(around.kind());
            if (declares || is_anonymous(&around))
                && let Some(owner) = self.class_declared_by(&around)
                && self.member_type(owner, name) == Some(class)
            {
                return hidden && self.is_generic(owner);
            }
            hidden |= if declares {
                is_static_type(&around)
            } else {
                is_static_member(&around)
            };
        }
        false
    }

    /// Whether `class` belongs to an instance of the class around it.
    fn is_inner(&self, class: TypeId<'db>) -> bool {
        let db = self.cx.db();
        if vlie_hir_queries::is_local_or_anonymous(db, class) {
            vlie_hir_queries::is_inner_body_class(db, class)
        } else {
            self.cx.type_decl(class).is_inner_class(db)
        }
    }

    /// Whether `class`, or a class that an instance of it belongs to, has
    /// type parameters.
    fn is_generic(&self, class: TypeId<'db>) -> bool {
        let (db, view) = (self.cx.db(), self.cx.view());
        let mut around = Some(class);
        while let Some(class) = around {
            if !vlie_hir_queries::class_type_params(db, view, class).is_empty() {
                return true;
            }
            around = self
                .is_inner(class)
                .then(|| self.enclosing(class))
                .flatten();
        }
        false
    }

    /// `class`, which `names` names at `at`, with the type arguments that
    /// are written after its qualifier's names, if any are, and after its
    /// own. As many of them as a class has type parameters make a type, and
    /// one that is primitive or doesn't resolve an erroneous one.
    fn with_arguments(
        &self,
        at: &SyntaxNode,
        class: TypeId<'db>,
        names: &[&Name],
        qualifier: &[Box<[TypeRef]>],
        own: &[TypeRef],
    ) -> Written<'db> {
        let db = self.cx.db();
        let outer = qualifier.iter().enumerate().filter(|(_, a)| !a.is_empty());
        let written: Vec<(Option<TypeId<'db>>, &[TypeRef])> = outer
            .map(|(at_name, args)| (self.class_named(at, &names[..=at_name]), &**args))
            .chain((!own.is_empty()).then_some((Some(class), own)))
            .collect();
        let fits = |(class, args): &(Option<TypeId<'db>>, &[TypeRef])| {
            class.is_some_and(|class| {
                let parameters = vlie_hir_queries::class_type_params(db, self.cx.view(), class);
                parameters.len() == args.len()
            })
        };
        if written.is_empty() {
            return Written::Class(class);
        }
        if !written.iter().all(fits) {
            return Written::Unresolved;
        }
        let unknown =
            written
                .iter()
                .flat_map(|(_, args)| args.iter())
                .any(|argument| match argument.unannotated() {
                    TypeRef::Primitive(_) => true,
                    TypeRef::Named { .. } | TypeRef::Array { .. } => {
                        self.written_at(at, argument).is_erroneous()
                    }
                    _ => false,
                });
        if unknown {
            Written::UnresolvedArgument
        } else {
            Written::Parameterized(class)
        }
    }

    /// The classes of the bounds of the type variable `name` in scope at
    /// `at`, each read where the variable is declared, a bound that is a
    /// variable itself giving its own. `open` holds the declarations being
    /// read, so bounds in a cycle give `None`, as one that doesn't resolve
    /// does.
    pub(super) fn bounds(
        &self,
        at: &SyntaxNode,
        name: &str,
        open: &mut FxHashSet<(TextRange, SmolStr)>,
    ) -> Option<Vec<TypeId<'db>>> {
        let (declaration, param) = declaring(at, name)?;
        if !open.insert((declaration.text_range(), SmolStr::new(name))) {
            return None;
        }
        let scope = context_of(&declaration);
        let mut out = Vec::new();
        // `A & B` is one bound holding both.
        let bounds = param
            .bounds
            .iter()
            .flat_map(|bound| match bound.unannotated() {
                TypeRef::Intersection(parts) => parts.iter().collect(),
                _ => vec![bound],
            });
        for bound in bounds {
            match bound.unannotated() {
                TypeRef::Named {
                    qualifier, name, ..
                } if qualifier.is_empty() && self.cx.names_type_variable(&scope, name.as_str()) => {
                    out.extend(self.bounds(&scope, name.as_str(), open)?);
                }
                // Its type arguments can name the variable itself.
                TypeRef::Named {
                    qualifier, name, ..
                } => {
                    let names: Vec<&Name> = qualifier.iter().chain([name]).collect();
                    out.push(self.class_named(&scope, &names)?);
                }
                _ => return None,
            }
        }
        if param.bounds.is_empty() {
            out.push(self.object()?);
        }
        Some(out)
    }

    /// The erasure of a written type by name, or `None` when it doesn't
    /// resolve.
    pub(super) fn erasure(&self, written: &Written<'db>) -> Option<String> {
        let db = self.cx.db();
        match written {
            Written::Primitive(p) => Some(format!("{p:?}")),
            // Two bodies can each declare a class of one name.
            Written::Class(tid) | Written::Parameterized(tid)
                if vlie_hir_queries::is_local_or_anonymous(db, *tid) =>
            {
                Some(format!("{:?}", tid.origin(db)))
            }
            Written::Class(tid) | Written::Parameterized(tid) => {
                let ty = Type::new(
                    db,
                    TypeKind::Applied {
                        base: *tid,
                        args: Box::new([]),
                        outer: None,
                    },
                    Nullability::NotNull,
                );
                vlie_inference_bodies::parameter_erasure_name(db, self.cx.view(), ty)
            }
            Written::Variable(variable) => variable
                .bounds
                .first()
                .and_then(|bound| self.erasure(&Written::Class(*bound))),
            Written::Array(element) => Some(format!("{}[]", self.erasure(element)?)),
            Written::Unresolved | Written::UnresolvedArgument => None,
        }
    }

    /// Whether the written type is the erasure named `erased`. A type
    /// variable and a type with arguments are none (JLS 4.6).
    pub(super) fn is_erasure(&self, written: &Written<'db>, erased: &str) -> bool {
        match written {
            Written::Unresolved => true,
            Written::UnresolvedArgument | Written::Parameterized(_) | Written::Variable(_) => false,
            Written::Primitive(_) | Written::Class(_) => {
                self.erasure(written).is_none_or(|name| name == erased)
            }
            Written::Array(element) => erased
                .strip_suffix("[]")
                .is_some_and(|erased| self.is_erasure(element, erased)),
        }
    }

    /// Whether the written type's erasure is the type named `declared` or a
    /// subtype of it. A type variable is one when a bound of it is, or when
    /// its bounds can't be told.
    pub(super) fn subtype_of(&self, written: &Written<'db>, declared: &str) -> bool {
        let class = |class: TypeId<'db>| {
            self.supertypes_of(class)
                .0
                .into_iter()
                .any(|sup| self.erasure(&Written::Class(sup)).as_deref() == Some(declared))
        };
        match written {
            Written::Primitive(p) => format!("{p:?}") == declared || primitive_widens(*p, declared),
            Written::Class(tid) | Written::Parameterized(tid) => class(*tid),
            Written::Variable(variable) => {
                variable.bounds.is_empty() || variable.bounds.iter().copied().any(class)
            }
            Written::Array(element) => match declared.strip_suffix("[]") {
                Some(declared) => match &**element {
                    // An array of a primitive type is no array of a wider one.
                    Written::Primitive(p) => format!("{p:?}") == declared,
                    element => self.subtype_of(element, declared),
                },
                None => matches!(
                    declared,
                    "java.lang.Object" | "java.lang.Cloneable" | "java.io.Serializable"
                ),
            },
            Written::Unresolved | Written::UnresolvedArgument => false,
        }
    }

    /// Whether the written type, whose erasure is a subtype of the erasure
    /// of `declared`, is one with its type arguments too. A raw type is no
    /// subtype of a parameterized one (JLS 4.10.2). It is one where the
    /// arguments can't be compared.
    pub(super) fn takes_arguments(&self, written: &Parameter<'db>, declared: Type<'db>) -> bool {
        let db = self.cx.db();
        let view = self.cx.view();
        let element = |mut ty: Type<'db>| {
            while let TypeKind::Array(inner) = ty.kind(db) {
                ty = *inner;
            }
            ty
        };
        let parameterized = matches!(
            element(declared).kind(db),
            TypeKind::Applied { args, .. } if !args.is_empty()
        );
        if !parameterized || declared.has_error(db) {
            return true;
        }
        let Some(ty) = written.written.as_ref().map(|t| self.type_of(t)) else {
            return true;
        };
        if matches!(written.ty.element(), Written::Variable(_)) || ty.has_error(db) {
            return true;
        }
        !vlie_inference_bodies::is_raw_class_type(db, view, element(ty))
            && vlie_inference_bodies::is_subtype_in_scope(db, view, ty, declared)
    }

    /// `ty` as the class around the comment reads it, an error type where it
    /// names a type variable of a method.
    pub(super) fn type_of(&self, ty: &TypeRef) -> Type<'db> {
        vlie_inference_bodies::resolve_type_ref_with_owner(
            self.cx.db(),
            &self.cx.import_map(),
            ty,
            self.named_class(),
        )
    }
}

/// The declaration around `at` that declares the type parameter `name`, with
/// that parameter.
fn declaring(at: &SyntaxNode, name: &str) -> Option<(SyntaxNode, TypeParam)> {
    use vlie_syntax_kind::SyntaxKind::TYPE_PARAM_LIST;
    at.ancestors().skip(1).find_map(|declaration| {
        let list = declaration
            .children()
            .find(|c| c.kind() == TYPE_PARAM_LIST)?;
        let param = vlie_item_tree::java_type_params(&list)
            .into_iter()
            .find(|p| p.name.as_str() == name)?;
        Some((declaration, param))
    })
}

/// Whether a static declaration stands between `at` and the one that declares
/// the type variable `name`, which hides the variable from `at` (JLS 8.1.3).
/// A static member hides those of classes only, and a static type those of a
/// method around it too.
fn is_hidden(at: &SyntaxNode, name: &str) -> bool {
    use vlie_syntax_kind::SyntaxKind::{CONSTRUCTOR_DECL, METHOD_DECL};
    let Some((declaration, _)) = declaring(at, name) else {
        return false;
    };
    let of_class = !matches!(declaration.kind(), METHOD_DECL | CONSTRUCTOR_DECL);
    at.ancestors()
        .skip(1)
        .take_while(|around| *around != declaration)
        .any(|around| {
            if is_type_declaration(around.kind()) {
                is_static_type(&around)
            } else {
                of_class && is_static_member(&around)
            }
        })
}

/// Whether `node` is a static field, method or initializer: as written, or as
/// a field of an interface.
fn is_static_member(node: &SyntaxNode) -> bool {
    has_static(node)
        || node.kind() == vlie_syntax_kind::SyntaxKind::FIELD_DECL && is_of_interface(node)
}

/// Whether the type `declaration` declares is static: as written, as every
/// interface, enum and record is, or as a member of an interface.
fn is_static_type(declaration: &SyntaxNode) -> bool {
    declaration.kind() != vlie_syntax_kind::SyntaxKind::CLASS_DECL
        || has_static(declaration)
        || is_of_interface(declaration)
}

/// Whether `member` stands in the body of an interface.
fn is_of_interface(member: &SyntaxNode) -> bool {
    use vlie_syntax_kind::SyntaxKind::{ANNOTATION_DECL, INTERFACE_DECL};
    member
        .parent()
        .and_then(|body| body.parent())
        .is_some_and(|around| matches!(around.kind(), INTERFACE_DECL | ANNOTATION_DECL))
}

/// Whether `declaration` is written with the modifier `static`.
fn has_static(declaration: &SyntaxNode) -> bool {
    use vlie_syntax_kind::SyntaxKind::{MODIFIER_LIST, STATIC_KW};
    let holds = |node: &SyntaxNode| node.children_with_tokens().any(|e| e.kind() == STATIC_KW);
    holds(declaration)
        || declaration
            .children()
            .any(|list| list.kind() == MODIFIER_LIST && holds(&list))
}
