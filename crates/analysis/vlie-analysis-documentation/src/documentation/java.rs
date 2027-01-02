// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What a reference in a Java documentation comment names, as javac resolves
//! it (`JavacTrees.attributeDocReference`): from the documented declaration's
//! scope, its qualifier as a type, then a package, a module or a member of
//! the class around the comment, and its member through that class's
//! supertypes and, without a qualifier, the classes around it.

mod body;
mod members;
mod targets;
mod types;

pub(super) use targets::reference_of;
pub use targets::set_memo_capacity;
pub use targets::{DocReferenceTargets, ReferenceTarget, doc_reference_targets};

use smol_str::SmolStr;
use vlie_item_tree::{Name, TypeRef};
use vlie_parse_queries::SyntaxNode;
use vlie_parse_queries::doc_comment::DocReference;
use vlie_salsa::TypeId;

use vlie_analysis_semantic_context::semantic::SemanticContext;

pub(super) use body::declaration_target;
use types::{Parameter, Variable, Written};

/// What a reference names.
#[derive(Clone, Debug, PartialEq, Eq, salsa::SalsaValue)]
pub enum JavaDocTarget<'db> {
    /// A class or interface, one a body declares included, or before javac
    /// 27 an array of one. The default constructor of a class is its class.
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

/// The scope a documentation comment's references are read in.
pub struct JavaDocScope<'a, 'db> {
    cx: &'a SemanticContext<'db>,
    /// The node that the scopes around the comment are the ancestors of: one
    /// of the documented declaration, so that its type parameters and members
    /// are in scope. javac reads the comment of a declaration in a body where
    /// that declaration stands, so it is the declaration itself there.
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

impl<'a, 'db> JavaDocScope<'a, 'db> {
    /// The scope of the comment of the declaration `decl`.
    pub fn new(cx: &'a SemanticContext<'db>, decl: &SyntaxNode) -> Self {
        let context = if body::declared_in_body(decl) {
            decl.clone()
        } else {
            context_of(decl)
        };
        Self { cx, context }
    }

    /// What `reference` names.
    fn resolve(&self, reference: &DocReference) -> JavaDocTarget<'db> {
        let params: Option<Vec<Parameter<'db>>> = reference.params.as_ref().map(|params| {
            params
                .iter()
                .map(|p| self.parameter(&p.type_text))
                .collect()
        });
        match self.named(reference, params.as_deref()) {
            // The type that doesn't resolve could be one the method takes.
            JavaDocTarget::Unresolved if params.iter().flatten().any(|p| p.ty.is_erroneous()) => {
                JavaDocTarget::NotInScope
            }
            target => target,
        }
    }

    /// What `reference` names, `params` being the parameter types it writes.
    fn named(
        &self,
        reference: &DocReference,
        params: Option<&[Parameter<'db>]>,
    ) -> JavaDocTarget<'db> {
        if let Some(module) = &reference.module {
            if !self.module_exists(module) {
                return JavaDocTarget::MissingModule(module.clone());
            }
            return match &reference.type_text {
                Some(qualifier) => self.in_module(module, qualifier, reference, params),
                None if reference.member.is_none() => JavaDocTarget::Module,
                None => JavaDocTarget::Unresolved,
            };
        }
        let Some(qualifier) = &reference.type_text else {
            return match &reference.member {
                Some(member) => self.unqualified(member, params, false),
                None => self.page(),
            };
        };
        let written = self.written_text(qualifier);
        if matches!(written, Written::Array(_))
            && !written.is_erroneous()
            && self.read_by_javac_27()
        {
            return JavaDocTarget::Unresolved;
        }
        match written.element() {
            Written::Class(owner) | Written::Parameterized(owner) => {
                self.of_class(*owner, reference, params)
            }
            Written::Primitive(_) => {
                if reference.fragment.is_some() {
                    JavaDocTarget::Unresolved
                } else if reference.member.is_none() {
                    JavaDocTarget::Primitive
                } else {
                    // javac fails outright on a member of a primitive type.
                    JavaDocTarget::Unknown
                }
            }
            Written::Variable(variable) => self.of_variable(variable, reference, params),
            _ => match self.of_unnamed_package(qualifier) {
                Some(class) => self.of_class(class, reference, params),
                None => self.not_a_type(reference, qualifier),
            },
        }
    }

    /// What `##fragment` alone names a part of: the page of the innermost
    /// class around the comment, or of its package or module.
    fn page(&self) -> JavaDocTarget<'db> {
        use vlie_syntax_kind::SyntaxKind::{MODULE_DECL, PACKAGE_DECL};
        if let Some(class) = self.class_around(&self.context) {
            return JavaDocTarget::Type(class);
        }
        let around = |kind| self.context.ancestors().any(|n| n.kind() == kind);
        if around(PACKAGE_DECL) {
            JavaDocTarget::Package
        } else if around(MODULE_DECL) {
            JavaDocTarget::Module
        } else {
            JavaDocTarget::Unknown
        }
    }

    /// `reference` read in the class `owner` its qualifier names.
    fn of_class(
        &self,
        owner: TypeId<'db>,
        reference: &DocReference,
        params: Option<&[Parameter<'db>]>,
    ) -> JavaDocTarget<'db> {
        match &reference.member {
            Some(member) => self.member(owner, member, params, true),
            None => JavaDocTarget::Type(owner),
        }
    }

    /// `reference` read in the type variable its qualifier names, a member
    /// of which is one of its bounds'.
    fn of_variable(
        &self,
        variable: &Variable<'db>,
        reference: &DocReference,
        params: Option<&[Parameter<'db>]>,
    ) -> JavaDocTarget<'db> {
        let bounds = &variable.bounds;
        let Some(member) = &reference.member else {
            return JavaDocTarget::TypeVariable {
                name: variable.name.clone(),
                bound: bounds.first().copied(),
            };
        };
        let Some(first) = bounds.first() else {
            return JavaDocTarget::Unknown;
        };
        if bounds.len() == 1 {
            return self.member(*first, member, params, true);
        }
        // The class javac makes of several bounds extends `Object` where
        // each of them is an interface, and has no constructor.
        let object = self.is_interface(*first).then(|| self.object()).flatten();
        self.first_named(object.into_iter().chain(bounds.iter().copied()), |class| {
            if self.is_named(class, member) {
                return JavaDocTarget::Unresolved;
            }
            self.member(class, member, params, true)
        })
    }

    /// What `search` finds in the first of `classes` that has it, and
    /// `Unknown` when a class without it could still hide it.
    fn first_named(
        &self,
        classes: impl Iterator<Item = TypeId<'db>>,
        search: impl Fn(TypeId<'db>) -> JavaDocTarget<'db>,
    ) -> JavaDocTarget<'db> {
        let mut missing = JavaDocTarget::Unresolved;
        for class in classes {
            match search(class) {
                JavaDocTarget::Unresolved => {}
                JavaDocTarget::Unknown => missing = JavaDocTarget::Unknown,
                found => return found,
            }
        }
        missing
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
        params: Option<&[Parameter<'db>]>,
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
        let held = |class: TypeId<'db>| {
            self.read_by_javac_27()
                && vlie_analysis_modules::module_graph::module_holds_class(
                    db,
                    self.cx.file(),
                    module,
                    class,
                )
        };
        let written = self.written_text(qualifier);
        if let Written::Variable(variable) = &written
            && self.named_class().is_some_and(held)
        {
            return self.of_variable(variable, reference, params);
        }
        let indexed = |class: &TypeId<'db>| !vlie_hir_queries::is_local_or_anonymous(db, *class);
        if let Some(owner) = written.class().filter(indexed) {
            if held(owner) {
                return self.of_class(owner, reference, params);
            }
            let fqn = owner.fqn(db);
            let qualified: Vec<&str> = std::iter::once(fqn.package.as_str())
                .filter(|p| !p.is_empty())
                .chain(fqn.class_path.iter().map(SmolStr::as_str))
                .collect();
            // A name the file's imports resolve isn't one in the module.
            if qualified.join(".") == dotted {
                return if sees(&fqn.package) {
                    self.of_class(owner, reference, params)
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
        self.unqualified(name, None, false)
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
        if self.module_exists(&dotted) {
            return JavaDocTarget::Module;
        }
        let identifier = dotted
            .chars()
            .all(|c| c.is_alphanumeric() || c == '_' || c == '$');
        if !identifier {
            return JavaDocTarget::NotInScope;
        }
        match self.unqualified(&dotted, None, true) {
            JavaDocTarget::Unresolved => JavaDocTarget::NotInScope,
            found => found,
        }
    }

    fn module_exists(&self, name: &str) -> bool {
        vlie_analysis_modules::module_graph::module_resolved(self.cx.db(), self.cx.file(), name)
    }

    /// A member written with no qualifier: of the innermost class around the
    /// comment, its supertypes and the classes around it. `innermost` leaves
    /// those out, as for a name without `#`.
    fn unqualified(
        &self,
        name: &str,
        params: Option<&[Parameter<'db>]>,
        innermost: bool,
    ) -> JavaDocTarget<'db> {
        match self.page() {
            JavaDocTarget::Type(class) => self.member(class, name, params, innermost),
            // A package or a module has no member.
            JavaDocTarget::Package | JavaDocTarget::Module => JavaDocTarget::Unresolved,
            _ => JavaDocTarget::Unknown,
        }
    }

    /// The innermost class around the comment that no body declares.
    fn named_class(&self) -> Option<TypeId<'db>> {
        let in_body = self
            .context
            .ancestors()
            .filter(|n| {
                vlie_analysis_symbols::navigation::is_type_declaration(n.kind())
                    && body::declared_in_body(n)
            })
            .last();
        let around = in_body.and_then(|class| class.parent());
        self.cx.class_at(
            &self.cx.import_map(),
            around.as_ref().unwrap_or(&self.context),
        )
    }

    fn object(&self) -> Option<TypeId<'db>> {
        let object = TypeRef::named([Name::new("java"), Name::new("lang")], Name::new("Object"));
        self.cx.resolve_type_ref_at(&self.context, &object)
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
