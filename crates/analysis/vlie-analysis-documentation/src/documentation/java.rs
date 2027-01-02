// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What a reference in a Java documentation comment names, as javac resolves
//! it (`JavacTrees.attributeDocReference`): from the documented declaration's
//! scope, its qualifier as a type, then a package, a module or a member of
//! the class around the comment, and its member through that class's
//! supertypes and, without a qualifier, the classes around it.

mod targets;

pub use targets::{DocReferenceTargets, ReferenceTarget, doc_reference_targets};
pub use targets::{reference_of, set_memo_capacity};

use rowan::TextRange;
use rustc_hash::FxHashSet;
use smol_str::SmolStr;
use vlie_declaration_types::{DeclKind, MemberDecl, MemberDeclKind};
use vlie_item_tree::{MemberItem, Name, PrimitiveType, TypeRef};
use vlie_parse_queries::SyntaxNode;
use vlie_parse_queries::doc_comment::DocReference;
use vlie_parse_queries::parser::parse_java_type;
use vlie_salsa::TypeId;
use vlie_type_model::{Nullability, Type, TypeKind};

use vlie_analysis_semantic_context::semantic::{
    SemanticContext, TypeNameAt, enclosing_class_path, type_name_at,
};

/// What a reference names.
#[derive(Clone, Debug, PartialEq, Eq, salsa::SalsaValue)]
pub enum JavaDocTarget<'db> {
    /// A class or interface, or before javac 27 an array of one.
    Type(TypeId<'db>),
    /// A type parameter in scope.
    TypeVariable {
        /// Its name.
        name: SmolStr,
        /// The class of its leftmost bound, `Object` for none, or `None`
        /// when the bound doesn't resolve.
        bound: Option<TypeId<'db>>,
    },
    /// A primitive type, or before javac 27 an array of one.
    Primitive,
    /// A package.
    Package,
    /// A module.
    Module,
    /// A field, method or constructor.
    Member {
        /// The class that declares it.
        owner: TypeId<'db>,
        /// Its index among the class's members.
        index: u32,
        /// Whether it is a field or an enum constant.
        field: bool,
    },
    /// A member of an anonymous class, with direct source navigation.
    Local {
        /// The range of its name in the file.
        range: TextRange,
        /// The class identity when lowering can locate the declaration.
        owner: Option<TypeId<'db>>,
        /// Its index among the class's members.
        index: u32,
        /// Whether it is a field.
        field: bool,
    },
    /// The class or package the reference is read in lacks what it names.
    Unresolved,
    /// Nothing in scope has the name, which a class path that isn't whole
    /// could provide.
    NotInScope,
    /// The reference's module doesn't exist.
    MissingModule(SmolStr),
    /// What it names can't be told: a supertype or a bound doesn't resolve.
    Unknown,
}

/// A written type, resolved.
#[derive(Clone)]
enum Written<'db> {
    Primitive(PrimitiveType),
    Class(TypeId<'db>),
    /// A type variable with the classes of its bounds, those of a variable
    /// that bounds it in its place; none when one doesn't resolve or the
    /// bounds run in a cycle.
    Variable(SmolStr, Vec<TypeId<'db>>),
    Array(Box<Written<'db>>),
    Unresolved,
}

/// The scope a documentation comment's references are read in.
pub struct JavaDocScope<'a, 'db> {
    cx: &'a SemanticContext<'db>,
    /// A node of the documented declaration, below its own node, so that its
    /// type parameters and members are in scope.
    context: SyntaxNode,
}

/// The node of the declaration `decl` from which its scope is read: the name
/// it declares, or itself.
fn context_of(decl: &SyntaxNode) -> SyntaxNode {
    use vlie_syntax_kind::SyntaxKind::{DECLARATOR, NAME};
    let name = |node: &SyntaxNode| node.children().find(|c| c.kind() == NAME);
    name(decl)
        .or_else(|| {
            decl.children()
                .find(|c| c.kind() == DECLARATOR)
                .and_then(|d| name(&d))
        })
        .or_else(|| decl.first_child())
        .unwrap_or_else(|| decl.clone())
}

/// The parameter types `reference` writes, `...` read as `[]` as javac
/// reads it.
fn params_of(reference: &DocReference) -> Option<Vec<SmolStr>> {
    reference.params.as_ref().map(|params| {
        params
            .iter()
            .map(|p| SmolStr::new(p.type_text.replace("...", "[]")))
            .collect()
    })
}

/// The type `written` spells.
fn type_ref_of(written: &str) -> Option<TypeRef> {
    let parse = parse_java_type(written);
    let root = SyntaxNode::new_root(parse.green().clone());
    root.children()
        .next()
        .map(|ty| vlie_item_tree::java_type_ref(&ty))
}

/// `long` accepts an `int` argument and so on (JLS 4.10.1).
fn primitive_subtype(sub: PrimitiveType, sup: &str) -> bool {
    use PrimitiveType as P;
    let wider: &[P] = match sub {
        P::Byte => &[P::Byte, P::Short, P::Int, P::Long, P::Float, P::Double],
        P::Short => &[P::Short, P::Int, P::Long, P::Float, P::Double],
        P::Char => &[P::Char, P::Int, P::Long, P::Float, P::Double],
        P::Int => &[P::Int, P::Long, P::Float, P::Double],
        P::Long => &[P::Long, P::Float, P::Double],
        P::Float => &[P::Float, P::Double],
        P::Double => &[P::Double],
        P::Boolean => &[P::Boolean],
        P::Void => &[P::Void],
    };
    wider.iter().any(|p| format!("{p:?}") == sup)
}

impl<'a, 'db> JavaDocScope<'a, 'db> {
    /// The scope of the comment of the declaration `decl`.
    pub fn new(cx: &'a SemanticContext<'db>, decl: &SyntaxNode) -> Self {
        Self {
            cx,
            context: context_of(decl),
        }
    }

    /// What `reference` names.
    pub fn resolve(&self, reference: &DocReference) -> JavaDocTarget<'db> {
        if let Some(module) = &reference.module {
            if !self.module_exists(module) {
                return JavaDocTarget::MissingModule(module.clone());
            }
            return match &reference.type_text {
                Some(qualifier) => self.in_module(module, qualifier, reference),
                None if reference.member.is_none() => JavaDocTarget::Module,
                None => JavaDocTarget::Unresolved,
            };
        }
        let Some(qualifier) = &reference.type_text else {
            return match &reference.member {
                Some(member) => self.unqualified(member, params_of(reference).as_deref()),
                // `##fragment` alone names a place on the class's own page.
                None if reference.fragment.is_some() => JavaDocTarget::Unknown,
                None => JavaDocTarget::Unresolved,
            };
        };
        let mut element = self.written_text(qualifier);
        if matches!(element, Written::Array(_)) && self.read_by_javac_27() {
            return JavaDocTarget::Unresolved;
        }
        while let Written::Array(inner) = element {
            element = *inner;
        }
        match element {
            Written::Class(owner) => self.of_class(owner, reference),
            Written::Primitive(_) => {
                // javac fails outright on a member of a primitive type.
                if reference.member.is_none() {
                    JavaDocTarget::Primitive
                } else {
                    JavaDocTarget::Unknown
                }
            }
            Written::Variable(name, bounds) => {
                let Some(member) = &reference.member else {
                    return JavaDocTarget::TypeVariable {
                        name,
                        bound: bounds.first().copied(),
                    };
                };
                // A member of a variable is one of its bounds'.
                let mut missing = if bounds.is_empty() {
                    JavaDocTarget::Unknown
                } else {
                    JavaDocTarget::Unresolved
                };
                for bound in bounds {
                    match self.member(bound, member, params_of(reference).as_deref(), true) {
                        JavaDocTarget::Unresolved => {}
                        JavaDocTarget::Unknown => missing = JavaDocTarget::Unknown,
                        found => return found,
                    }
                }
                missing
            }
            Written::Array(_) | Written::Unresolved => self.not_a_type(reference, qualifier),
        }
    }

    /// `reference` read in the class `owner` its qualifier names.
    fn of_class(&self, owner: TypeId<'db>, reference: &DocReference) -> JavaDocTarget<'db> {
        match &reference.member {
            Some(member) => self.member(owner, member, params_of(reference).as_deref(), true),
            None => JavaDocTarget::Type(owner),
        }
    }

    /// Whether the javac that compiles the file is 27 or later, which reads a
    /// reference to an array type as one that names nothing, and a type
    /// written after `module/` in the scope of the comment first.
    fn read_by_javac_27(&self) -> bool {
        let db = self.cx.db();
        vlie_salsa::resolve_target_versions(db, self.cx.file().file_id(db)).java_compiler
            >= vlie_core::JavaVersion::V27
    }

    /// A reference written after `module/`: a type in scope at the comment
    /// that the module holds, from javac 27 on, or what javac reads in that
    /// module, a qualified name alone, of a package the module sees.
    fn in_module(
        &self,
        module: &str,
        qualifier: &str,
        reference: &DocReference,
    ) -> JavaDocTarget<'db> {
        let db = self.cx.db();
        let dotted = erased_name(qualifier);
        let sees = |package: &str| {
            vlie_analysis_modules::module_graph::package_visible_to(
                db,
                self.cx.file(),
                module,
                package,
            )
        };
        if let Written::Class(owner) = self.written_text(qualifier) {
            if self.read_by_javac_27()
                && vlie_analysis_modules::module_graph::module_holds_class(
                    db,
                    self.cx.file(),
                    module,
                    owner,
                )
            {
                return self.of_class(owner, reference);
            }
            let fqn = owner.fqn(db);
            let qualified: Vec<&str> = std::iter::once(fqn.package.as_str())
                .filter(|p| !p.is_empty())
                .chain(fqn.class_path.iter().map(SmolStr::as_str))
                .collect();
            // A name the file's imports resolve isn't one in the module.
            if qualified.join(".") == dotted {
                return if sees(&fqn.package) {
                    self.of_class(owner, reference)
                } else {
                    JavaDocTarget::Unresolved
                };
            }
        }
        if reference.member.is_none()
            && vlie_declaration_index::package_exists(db, vlie_core::Language::Java, &dotted)
            && sees(&dotted)
        {
            return JavaDocTarget::Package;
        }
        JavaDocTarget::NotInScope
    }

    /// What `#name` names in this comment, as a `{@value}` with no reference
    /// reads the fields its declaration declares.
    pub fn own(&self, name: &str) -> JavaDocTarget<'db> {
        self.unqualified(name, None)
    }

    /// A qualifier that names no type: a package, a module, or, for one
    /// identifier alone, a member of the class around the comment.
    fn not_a_type(&self, reference: &DocReference, qualifier: &str) -> JavaDocTarget<'db> {
        let db = self.cx.db();
        let dotted: String = qualifier.split_whitespace().collect();
        if reference.member.is_none()
            && vlie_declaration_index::package_exists(db, vlie_core::Language::Java, &dotted)
        {
            return JavaDocTarget::Package;
        }
        if reference.member.is_some() {
            return JavaDocTarget::NotInScope;
        }
        if reference.params.is_none() && self.module_exists(&dotted) {
            return JavaDocTarget::Module;
        }
        let identifier = dotted
            .chars()
            .all(|c| c.is_alphanumeric() || c == '_' || c == '$');
        match self.named_class() {
            Some(owner) if identifier => {
                match self.member(owner, &dotted, params_of(reference).as_deref(), true) {
                    JavaDocTarget::Unresolved => JavaDocTarget::NotInScope,
                    found => found,
                }
            }
            _ => JavaDocTarget::NotInScope,
        }
    }

    fn module_exists(&self, name: &str) -> bool {
        let db = self.cx.db();
        let graph = vlie_analysis_modules::module_graph::module_graph(db);
        vlie_analysis_modules::module_graph::module_exists(db, &graph, self.cx.file(), name)
    }

    /// The innermost regular (top-level or member) named class around the
    /// comment, excluding local classes and classes nested inside anonymous or
    /// enum-constant bodies.
    fn named_class(&self) -> Option<TypeId<'db>> {
        use vlie_syntax_kind::SyntaxKind::{
            ANNOTATION_DECL, CLASS_DECL, ENUM_DECL, INTERFACE_DECL, RECORD_DECL,
        };
        let regular = self.context.ancestors().find(|node| {
            matches!(
                node.kind(),
                CLASS_DECL | INTERFACE_DECL | ENUM_DECL | RECORD_DECL | ANNOTATION_DECL
            ) && is_regular_named_class(node)
        })?;
        if let Some(tid) =
            vlie_analysis_semantic_context::semantic::common::declared_class(self.cx, &regular)
        {
            return Some(tid);
        }
        let db = self.cx.db();
        let path = enclosing_class_path(db, self.cx.file().file_id(db), &regular);
        (!path.is_empty())
            .then(|| vlie_name_resolution::class_on_path(db, &self.cx.import_map(), &path))
    }

    /// A member written with no qualifier: declared members of enclosing
    /// anonymous, local, and nested-in-anonymous bodies innermost-first,
    /// declared enclosing fields of surrounding named classes, supertypes of
    /// those local/anonymous bodies, and then the surrounding named class.
    fn unqualified(&self, name: &str, params: Option<&[SmolStr]>) -> JavaDocTarget<'db> {
        use vlie_syntax_kind::SyntaxKind::{
            ANNOTATION_DECL, CLASS_BODY, CLASS_DECL, CLASS_TYPE, ENUM_BODY, ENUM_CONSTANT,
            ENUM_DECL, EXTENDS_LIST, IMPLEMENTS_LIST, INTERFACE_DECL, NEW_EXPR, RECORD_DECL,
            SUPER_CLASS,
        };
        let is_named_decl = |kind| {
            matches!(
                kind,
                CLASS_DECL | INTERFACE_DECL | ENUM_DECL | RECORD_DECL | ANNOTATION_DECL
            )
        };
        let mut local_bodies = Vec::new();
        for body in self
            .context
            .ancestors()
            .filter(|n| matches!(n.kind(), CLASS_BODY | ENUM_BODY))
        {
            let Some(owner) = body.parent() else {
                continue;
            };
            if matches!(owner.kind(), NEW_EXPR | ENUM_CONSTANT) {
                local_bodies.push((body, owner));
            } else if is_named_decl(owner.kind()) {
                if is_regular_named_class(&owner) {
                    break;
                }
                local_bodies.push((body, owner));
            }
        }
        for (body, owner) in &local_bodies {
            if let Some(found) = self.body_member(body, owner, name, params) {
                return found;
            }
        }
        if params.is_none()
            && !local_bodies.is_empty()
            && let Some(outer) = self.named_class()
            && let Some((owner, index)) = self.declared_enclosing_field(outer, name)
        {
            return JavaDocTarget::Member {
                owner,
                index,
                field: true,
            };
        }
        let object = match self.object() {
            Written::Class(object) => Some(object),
            _ => None,
        };
        for (_, owner) in &local_bodies {
            if owner.kind() == NEW_EXPR {
                if let Some(created) = owner.children().find(|c| c.kind() == CLASS_TYPE) {
                    let supertype = self
                        .cx
                        .resolve_type_ref_at(owner, &vlie_item_tree::java_type_ref(&created));
                    let Some(supertype) = supertype else {
                        return JavaDocTarget::Unknown;
                    };
                    // The anonymous class extends `Object` also where the type
                    // written is an interface.
                    for class in std::iter::once(supertype).chain(object) {
                        let found = self.member(class, name, params, true);
                        if found != JavaDocTarget::Unresolved {
                            return found;
                        }
                    }
                }
            } else if is_named_decl(owner.kind()) {
                let mut supertypes = Vec::new();
                for clause in owner
                    .children()
                    .filter(|c| matches!(c.kind(), SUPER_CLASS | EXTENDS_LIST | IMPLEMENTS_LIST))
                {
                    for written in clause.children().filter(|c| c.kind() == CLASS_TYPE) {
                        let Some(supertype) = self.cx.resolve_type_ref_at(
                            &written,
                            &vlie_item_tree::java_type_ref(&written),
                        ) else {
                            return JavaDocTarget::Unknown;
                        };
                        supertypes.push(supertype);
                    }
                }
                if !matches!(owner.kind(), INTERFACE_DECL | ANNOTATION_DECL)
                    && let Some(obj) = object
                {
                    supertypes.push(obj);
                }
                for class in supertypes {
                    let found = self.member(class, name, params, true);
                    if found != JavaDocTarget::Unresolved {
                        return found;
                    }
                }
            }
        }
        match self.named_class() {
            Some(owner) => self.member(owner, name, params, false),
            // A package's or a module's comment has no class around it.
            None => JavaDocTarget::Unknown,
        }
    }

    /// A field declared directly in `owner` or one of its enclosing named
    /// classes, without descending into supertypes (matching `JavacTrees`
    /// field precedence).
    fn declared_enclosing_field(
        &self,
        owner: TypeId<'db>,
        name: &str,
    ) -> Option<(TypeId<'db>, u32)> {
        let db = self.cx.db();
        let needle = Name::new(name);
        for class in vlie_declarations_kotlin::class_and_enclosing(db, owner) {
            let decl = self.cx.type_decl(class);
            if let Some(member) = decl.members_by_name(db, &needle).iter().find(|m| {
                matches!(
                    m.kind,
                    MemberDeclKind::Field { .. } | MemberDeclKind::EnumConstant
                )
            }) {
                return Some((class, member.member_index));
            }
        }
        None
    }

    /// The member `name` that the local, anonymous, or nested-in-anonymous
    /// class body `body` declares: a field where no parameter list is written,
    /// and else a method taking them.
    fn body_member(
        &self,
        body: &SyntaxNode,
        owner_node: &SyntaxNode,
        name: &str,
        params: Option<&[SmolStr]>,
    ) -> Option<JavaDocTarget<'db>> {
        use vlie_syntax_kind::SyntaxKind::{DECLARATOR, FIELD_DECL, METHOD_DECL, NAME};
        let named = |node: &SyntaxNode| {
            node.children().find(|c| c.kind() == NAME).filter(|n| {
                vlie_analysis_semantic_context::semantic::common::ident_text(n).as_deref()
                    == Some(name)
            })
        };
        let owner =
            vlie_analysis_semantic_context::semantic::common::java_declared_or_anonymous_class(
                self.cx, owner_node,
            );
        // The `NAME` node holds the white space before the name too.
        let local = |name: SyntaxNode, index: usize, field| JavaDocTarget::Local {
            range: name
                .descendants_with_tokens()
                .filter_map(rowan::NodeOrToken::into_token)
                .find(|t| !t.kind().is_trivia())
                .map_or_else(|| name.text_range(), |t| t.text_range()),
            owner,
            index: index as u32,
            field,
        };
        let db = self.cx.db();
        let file = self.cx.file().file_id(db);
        let members = owner
            .and_then(|tid| vlie_hir_queries::local_or_anon_members(db, tid))
            .unwrap_or_else(|| vlie_item_tree::java_anonymous_class_members(file, body));
        if params.is_none()
            && let Some(field) = body
                .children()
                .filter(|c| c.kind() == FIELD_DECL)
                .flat_map(|f| f.children().filter(|c| c.kind() == DECLARATOR))
                .find_map(|d| named(&d))
            && let Some(index) = members.iter().position(
                |member| matches!(member, MemberItem::Field(f) if f.name.as_str() == name),
            )
        {
            return Some(local(field, index, true));
        }
        let methods = members
            .iter()
            .enumerate()
            .filter_map(|(index, member)| match member {
                MemberItem::Method(f) if f.name.as_str() == name => Some((index, f)),
                _ => None,
            });
        let nodes = body
            .children()
            .filter(|c| c.kind() == METHOD_DECL)
            .filter_map(|node| Some((named(&node)?, node)));
        let written = params.map(|params| self.written_all(params));
        let methods: Vec<_> = methods.zip(nodes).collect();
        [true, false].into_iter().find_map(|strict| {
            methods.iter().find_map(|((index, method), (name, _))| {
                let Some(written) = &written else {
                    return Some(local(name.clone(), *index, false));
                };
                // The parameter types are read where the method stands, so
                // its own type variables are in scope.
                let declared: Vec<Written<'db>> = method
                    .params
                    .iter()
                    .map(|p| self.written_at(name, &p.type_ref))
                    .collect();
                let erased: Vec<Option<String>> =
                    declared.iter().map(|d| self.erasure(d)).collect();
                let variables: Vec<bool> = declared
                    .iter()
                    .map(|d| matches!(d, Written::Variable(..)))
                    .collect();
                self.takes(written, &erased, &variables, strict)
                    .then(|| local(name.clone(), *index, false))
            })
        })
    }

    fn written_all(&self, params: &[SmolStr]) -> Vec<Written<'db>> {
        params.iter().map(|p| self.written_text(p)).collect()
    }

    /// The type a reference writes as `text`.
    fn written_text(&self, text: &str) -> Written<'db> {
        type_ref_of(text).map_or(Written::Unresolved, |t| self.written(&t))
    }

    /// The member `name` of `owner`: a method, or without a parameter list a
    /// field as well. `explicit` when the reference names its class, which
    /// leaves the classes around it out.
    fn member(
        &self,
        owner: TypeId<'db>,
        name: &str,
        params: Option<&[SmolStr]>,
        explicit: bool,
    ) -> JavaDocTarget<'db> {
        let db = self.cx.db();
        let written = params.map(|params| self.written_all(params));
        let constructor = owner
            .fqn(db)
            .class_path
            .last()
            .is_some_and(|simple| simple == name);
        let mut search = Search {
            complete: true,
            seen: FxHashSet::default(),
        };
        // javac looks for the parameter types' own erasures first, then for
        // supertypes of them.
        let method = [true, false].into_iter().find_map(|strict| {
            if constructor {
                self.constructor(owner, written.as_deref(), strict)
            } else {
                search.seen.clear();
                self.method(
                    &mut search,
                    owner,
                    name,
                    written.as_deref(),
                    strict,
                    explicit,
                )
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
                && written.as_ref().is_none_or(Vec::is_empty)
                && self.has_default_constructor(owner) =>
            {
                JavaDocTarget::Type(owner)
            }
            None if search.complete => JavaDocTarget::Unresolved,
            None => JavaDocTarget::Unknown,
        }
    }

    fn has_default_constructor(&self, owner: TypeId<'db>) -> bool {
        let db = self.cx.db();
        let decl = self.cx.type_decl(owner);
        decl.kind(db) == DeclKind::Class
            && !decl
                .members(db)
                .iter()
                .any(|m| matches!(m.kind, MemberDeclKind::Constructor { .. }))
    }

    fn constructor(
        &self,
        owner: TypeId<'db>,
        written: Option<&[Written<'db>]>,
        strict: bool,
    ) -> Option<(TypeId<'db>, u32)> {
        let db = self.cx.db();
        self.cx
            .type_decl(owner)
            .members(db)
            .iter()
            .filter(|m| matches!(m.kind, MemberDeclKind::Constructor { .. }))
            .find(|m| self.accepts(owner, m, written, strict))
            .map(|m| (owner, m.member_index))
    }

    fn method(
        &self,
        search: &mut Search<'db>,
        owner: TypeId<'db>,
        name: &str,
        written: Option<&[Written<'db>]>,
        strict: bool,
        explicit: bool,
    ) -> Option<(TypeId<'db>, u32)> {
        let db = self.cx.db();
        if !search.seen.insert(owner) {
            return None;
        }
        let decl = self.cx.type_decl(owner);
        let own = decl
            .members_by_name(db, &Name::new(name))
            .iter()
            .filter(|m| matches!(m.kind, MemberDeclKind::Method { .. }))
            .find(|m| self.accepts(owner, m, written, strict))
            .map(|m| m.member_index);
        if let Some(index) = own {
            return Some((owner, index));
        }
        for supertype in self.direct_supertypes(search, owner) {
            if let Some(found) = self.method(search, supertype, name, written, strict, explicit) {
                return Some(found);
            }
        }
        if !explicit
            && let Some(&enclosing) =
                vlie_declarations_kotlin::class_and_enclosing(db, owner).get(1)
        {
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
        let db = self.cx.db();
        if !search.seen.insert(owner) {
            return None;
        }
        let decl = self.cx.type_decl(owner);
        let own = decl
            .members_by_name(db, &Name::new(name))
            .iter()
            .find(|m| {
                matches!(
                    m.kind,
                    MemberDeclKind::Field { .. } | MemberDeclKind::EnumConstant
                )
            })
            .map(|m| m.member_index);
        if let Some(index) = own {
            return Some((owner, index));
        }
        if !explicit
            && let Some(&enclosing) =
                vlie_declarations_kotlin::class_and_enclosing(db, owner).get(1)
            && let Some(found) = self.field(search, enclosing, name, explicit)
        {
            return Some(found);
        }
        self.direct_supertypes(search, owner)
            .into_iter()
            .find_map(|supertype| self.field(search, supertype, name, explicit))
    }

    /// The superclass, then the interfaces, of `owner`. An interface has no
    /// superclass here, as javac searches no member of `Object` through one.
    fn direct_supertypes(&self, search: &mut Search<'db>, owner: TypeId<'db>) -> Vec<TypeId<'db>> {
        let db = self.cx.db();
        let supertypes = vlie_name_resolution::direct_supertypes_in(db, self.cx.view(), owner);
        search.complete &= supertypes.complete;
        let kind = self.cx.type_decl(owner).kind(db);
        let interface = kind.is_interface_like() || kind == DeclKind::AnnotationDecl;
        supertypes
            .superclass
            .filter(|_| !interface)
            .into_iter()
            .chain(supertypes.interfaces.iter().copied())
            .collect()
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
    /// written, their erasures when `strict`, and supertypes of them
    /// otherwise. A type that doesn't resolve matches any, as javac's
    /// erroneous type does.
    fn accepts(
        &self,
        owner: TypeId<'db>,
        member: &MemberDecl,
        written: Option<&[Written<'db>]>,
        strict: bool,
    ) -> bool {
        let Some(written) = written else {
            return true;
        };
        let db = self.cx.db();
        let (MemberDeclKind::Method { params, .. } | MemberDeclKind::Constructor { params, .. }) =
            &member.kind
        else {
            return false;
        };
        let count = self
            .cx
            .type_decl(owner)
            .member_param_count(db, member.member_index)
            .unwrap_or(params.len());
        if count != written.len() {
            return false;
        }
        let view = self.cx.view();
        let Some(erased) = vlie_inference_bodies::erased_parameter_names_given(
            db,
            view,
            owner,
            member.member_index,
            None,
        ) else {
            return true;
        };
        let erased: Vec<Option<String>> = erased.into_vec().into_iter().map(Some).collect();
        let variables =
            vlie_inference_bodies::type_variable_parameters(db, view, owner, member.member_index);
        self.takes(written, &erased, &variables, strict)
    }

    /// Whether parameters of the erasures `declared`, `variables` saying
    /// which are type variables, take the written types.
    fn takes(
        &self,
        written: &[Written<'db>],
        declared: &[Option<String>],
        variables: &[bool],
        strict: bool,
    ) -> bool {
        written.len() == declared.len()
            && written
                .iter()
                .zip(declared)
                .enumerate()
                .all(|(i, (written, declared))| {
                    let (Some(name), Some(declared)) = (self.erasure(written), declared) else {
                        return true;
                    };
                    name == *declared
                        || !strict
                            && !variables.get(i).copied().unwrap_or(false)
                            && self.subtype_of(written, declared)
                })
    }

    /// The erasure of a written type by name, or `None` when it doesn't
    /// resolve.
    fn erasure(&self, written: &Written<'db>) -> Option<String> {
        let db = self.cx.db();
        match written {
            Written::Primitive(p) => Some(format!("{p:?}")),
            Written::Class(tid) => {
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
            Written::Variable(_, bounds) => bounds
                .first()
                .and_then(|bound| self.erasure(&Written::Class(*bound))),
            Written::Array(element) => Some(format!("{}[]", self.erasure(element)?)),
            Written::Unresolved => None,
        }
    }

    /// Whether the written type is a subtype of the type named `declared`.
    fn subtype_of(&self, written: &Written<'db>, declared: &str) -> bool {
        match written {
            Written::Primitive(p) => primitive_subtype(*p, declared),
            Written::Class(tid) => self
                .supertypes_of(*tid)
                .0
                .into_iter()
                .any(|sup| self.erasure(&Written::Class(sup)).as_deref() == Some(declared)),
            Written::Array(element) => match declared.strip_suffix("[]") {
                Some(declared) => {
                    !matches!(**element, Written::Primitive(_))
                        && self.subtype_of(element, declared)
                }
                None => matches!(
                    declared,
                    "java.lang.Object" | "java.lang.Cloneable" | "java.io.Serializable"
                ),
            },
            Written::Variable(..) | Written::Unresolved => false,
        }
    }

    fn object(&self) -> Written<'db> {
        let object = TypeRef::named([Name::new("java"), Name::new("lang")], Name::new("Object"));
        self.cx
            .resolve_type_ref_at(&self.context, &object)
            .map_or(Written::Unresolved, Written::Class)
    }

    /// The type `ty` names where the comment stands, `Unresolved` when it or
    /// one of its type arguments names none.
    fn written(&self, ty: &TypeRef) -> Written<'db> {
        self.written_at(&self.context, ty)
    }

    /// [`Self::written`] for a type written at `at`.
    fn written_at(&self, at: &SyntaxNode, ty: &TypeRef) -> Written<'db> {
        match ty.unannotated() {
            TypeRef::Primitive(p) => Written::Primitive(*p),
            TypeRef::Array { element, .. } => match self.written_at(at, element) {
                Written::Unresolved => Written::Unresolved,
                element => Written::Array(Box::new(element)),
            },
            TypeRef::Named {
                qualifier,
                name,
                type_args,
                ..
            } => {
                let unknown_argument = type_args.iter().any(|a| {
                    matches!(
                        a.unannotated(),
                        TypeRef::Named { .. } | TypeRef::Array { .. }
                    ) && matches!(self.written_at(at, a), Written::Unresolved)
                });
                if unknown_argument {
                    return Written::Unresolved;
                }
                if qualifier.is_empty() && self.is_variable(at, name.as_str()) {
                    let bounds = self
                        .bounds(at, name.as_str(), &mut FxHashSet::default())
                        .unwrap_or_default();
                    return Written::Variable(SmolStr::new(name.as_str()), bounds);
                }
                self.cx
                    .resolve_type_ref_at(at, ty)
                    .map_or(Written::Unresolved, Written::Class)
            }
            _ => Written::Unresolved,
        }
    }

    fn is_variable(&self, at: &SyntaxNode, name: &str) -> bool {
        matches!(
            type_name_at(self.cx.db(), &self.cx.import_map(), at, name),
            TypeNameAt::TypeVar(_)
        )
    }

    /// The classes of the bounds of the type variable `name` in scope at
    /// `at`, each read where the variable is declared, a bound that is a
    /// variable itself giving its own. `open` holds the declarations being
    /// read, so bounds in a cycle give `None`, as one that doesn't resolve
    /// does.
    fn bounds(
        &self,
        at: &SyntaxNode,
        name: &str,
        open: &mut FxHashSet<(TextRange, SmolStr)>,
    ) -> Option<Vec<TypeId<'db>>> {
        use vlie_syntax_kind::SyntaxKind::TYPE_PARAM_LIST;
        let (declaration, param) = at.ancestors().find_map(|declaration| {
            let list = declaration
                .children()
                .find(|c| c.kind() == TYPE_PARAM_LIST)?;
            let param = vlie_item_tree::java_type_params(&list)
                .into_iter()
                .find(|p| p.name.as_str() == name)?;
            Some((declaration, param))
        })?;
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
                } if qualifier.is_empty() && self.is_variable(&scope, name.as_str()) => {
                    out.extend(self.bounds(&scope, name.as_str(), open)?);
                }
                bound => out.push(self.cx.resolve_type_ref_at(&scope, bound)?),
            }
        }
        if param.bounds.is_empty() {
            match self.object() {
                Written::Class(object) => out.push(object),
                _ => return None,
            }
        }
        Some(out)
    }
}

/// The name a qualifier writes, without type arguments, array brackets or
/// white space.
fn erased_name(qualifier: &str) -> String {
    let mut depth = 0usize;
    qualifier
        .chars()
        .filter(|c| match c {
            '<' => {
                depth += 1;
                false
            }
            '>' => {
                depth = depth.saturating_sub(1);
                false
            }
            '[' | ']' => false,
            c => depth == 0 && !c.is_whitespace(),
        })
        .collect()
}

/// Whether `node` is a top-level class or a member class through named type
/// declarations alone (not a local class in a block or a class nested inside
/// an anonymous class or enum-constant body).
fn is_regular_named_class(node: &SyntaxNode) -> bool {
    use vlie_syntax_kind::SyntaxKind::{
        ANNOTATION_DECL, CLASS_BODY, CLASS_DECL, ENUM_BODY, ENUM_DECL, INTERFACE_DECL, RECORD_DECL,
        SOURCE_FILE,
    };
    node.ancestors().skip(1).all(|ancestor| {
        matches!(
            ancestor.kind(),
            CLASS_BODY
                | ENUM_BODY
                | CLASS_DECL
                | INTERFACE_DECL
                | ENUM_DECL
                | RECORD_DECL
                | ANNOTATION_DECL
                | SOURCE_FILE
        )
    })
}

/// The state of one walk of a class's supertypes.
struct Search<'db> {
    /// Whether every supertype walked resolved.
    complete: bool,
    seen: FxHashSet<TypeId<'db>>,
}
