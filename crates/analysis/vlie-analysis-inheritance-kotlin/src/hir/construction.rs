// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Instance access while a Kotlin constructor's dispatch receiver is unavailable.

use std::cell::{OnceCell, RefCell};

use crate::semantic::construction::{
    kt_call_args, kt_class_body, kt_delegation_call, kt_primary_param_list,
    kt_secondary_constructors, kt_secondary_param_list,
};
use rowan::TextRange;
use rustc_hash::{FxHashMap, FxHashSet};
use smol_str::SmolStr;
use vlie_analysis_declarations_kotlin::semantic::modifiers::has_modifier;
use vlie_analysis_hir_context::HirFileCheck;
use vlie_analysis_semantic_context::semantic::SemanticContext;
use vlie_analysis_semantic_context::semantic::common::declared_class;
use vlie_core::Language;
use vlie_diagnostics::{Diagnostic, DiagnosticKind};
use vlie_hir_queries::{DefKind, Expr, ExprId, FunctionLoc};
use vlie_item_tree::Modifiers;
use vlie_name_resolution::ResolvedName;
use vlie_parse_queries::SyntaxNode;
use vlie_salsa::{Db, SourceFile, TypeId};
use vlie_syntax_kind::SyntaxKind;
use vlie_type_model::TypeKind;

// ── K24005 KInstanceAccessBeforeSuperCall (Kotlin) ───────────────────────────

/// K24005 — an instance member of the class or object being constructed (a
/// property or a member function declared directly in its body) is read in the
/// arguments of a constructor call that runs before the instance exists: the
/// header's supertype initializer (`class D : Base(args)`, `object D :
/// Base(args)` or `object : Base(args)`), or the `super(args)` or `this(args)`
/// call of a secondary constructor.
///
/// kotlinc passes over an instance that doesn't exist yet and reports it only
/// when nothing else has the name. `this@D.name` always reads the member,
/// whatever a parameter or a local is named. `this.name` does so unless
/// another instance is in scope there, such as a companion object or the
/// instance around an inner class. A bare name also needs no parameter of the
/// constructor, no binding within the arguments and no declaration around the
/// class or visible in its file to have it.
///
/// An object literal in the arguments has its supertypes' members in scope
/// first, so a name that one of them may have is left alone. A lambda's
/// resolved receiver and lexical bindings determine which instance it reads.
/// Compiler ref: FIR
/// `INSTANCE_ACCESS_BEFORE_SUPER_CALL`.
pub struct KotlinInstanceAccessBeforeSuperCallCheck;

impl HirFileCheck for KotlinInstanceAccessBeforeSuperCallCheck {
    fn name(&self) -> &'static str {
        "KotlinInstanceAccessBeforeSuperCallCheck"
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::KInstanceAccessBeforeSuperCall]
    }

    fn check<'db>(&self, cx: &SemanticContext<'db>, out: &mut Vec<Diagnostic>) {
        let sites = OnceCell::new();
        for node in cx.cst_root().descendants().filter(is_class_node) {
            check_class(&node, cx, &sites, out);
        }
    }
}

fn check_class<'db>(
    node: &SyntaxNode,
    cx: &SemanticContext<'db>,
    sites: &OnceCell<AccessSites<'db>>,
    out: &mut Vec<Diagnostic>,
) {
    let members = kt_instance_member_names(node);
    if members.is_empty() {
        return;
    }
    let class_name = kt_declared_name(node);
    let own = OnceCell::new();
    let mut report = |args: &SyntaxNode, params: Option<SyntaxNode>| {
        let mut reads = InstanceReads {
            class_name: class_name.as_deref(),
            members: &members,
            bound: params.iter().flat_map(kt_param_names).collect(),
            this_is_class: true,
            bare_names: true,
            supertypes: Vec::new(),
            found: Vec::new(),
        };
        reads.walk(args);
        for read in reads.found {
            let own = *own.get_or_init(|| class_identity(cx, node));
            let elsewhere = resolved_read_elsewhere(cx, own, &read, sites)
                || match read.access {
                    Access::Bare => {
                        let inherited = |ty| literal_may_inherit(cx, ty, &read.name);
                        read.supertypes.iter().any(inherited) || named_outside(cx, node, &read.name)
                    }
                    Access::This => has_other_this(cx, node),
                    Access::LabeledThis => false,
                };
            if elsewhere {
                continue;
            }
            out.push(Diagnostic::with_args(
                DiagnosticKind::KInstanceAccessBeforeSuperCall,
                read.at.text_range(),
                [read.name],
            ));
        }
    };

    if let Some(args) = kt_header_super_call_args(node) {
        report(&args, kt_primary_param_list(node));
    }
    for sec in kt_secondary_constructors(node) {
        if let Some(args) = kt_delegation_call(&sec).as_ref().and_then(kt_call_args) {
            report(&args, kt_secondary_param_list(&sec));
        }
    }
}

/// A read of an instance member.
struct InstanceRead {
    name: SmolStr,
    at: SyntaxNode,
    access: Access,
    /// The supertypes of the object literals around a bare name, whose members
    /// are in scope before those of the class.
    supertypes: Vec<SyntaxNode>,
}

/// How a read names the instance.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Access {
    /// `name`.
    Bare,
    /// `this.name`.
    This,
    /// `this@Class.name`.
    LabeledThis,
}

/// The walk over the arguments of one constructor call.
struct InstanceReads<'a> {
    class_name: Option<&'a str>,
    members: &'a FxHashSet<SmolStr>,
    /// The names bound at the node being walked, outermost first. A scope
    /// drops its own when the walk leaves it.
    bound: Vec<SmolStr>,
    /// Whether an unlabeled `this` is the class.
    this_is_class: bool,
    /// Whether the receivers in scope are known, so that a bare name that
    /// nothing binds can only be the class's member.
    bare_names: bool,
    /// The supertypes of the object literals around the node being walked.
    supertypes: Vec<SyntaxNode>,
    found: Vec<InstanceRead>,
}

impl InstanceReads<'_> {
    fn walk(&mut self, node: &SyntaxNode) {
        match node.kind() {
            SyntaxKind::KT_NAME_EXPR => {
                if self.bare_names
                    && let Some(name) = kt_ident_of(node)
                    && !self.bound.contains(&name)
                {
                    self.read(name, node.clone(), Access::Bare);
                }
            }
            SyntaxKind::KT_DOT_EXPR | SyntaxKind::KT_SAFE_ACCESS_EXPR => {
                if let Some(receiver) = node.children().next()
                    && let Some(access) = self.class_instance(&receiver)
                    && let Some(name_ref) = node
                        .children()
                        .find(|c| c.kind() == SyntaxKind::KT_NAME_REF)
                    && let Some(name) = kt_ident_of(&name_ref)
                {
                    self.read(name, name_ref, access);
                }
                self.walk_children(node);
            }
            SyntaxKind::KT_BLOCK
            | SyntaxKind::KT_WHEN_EXPR
            | SyntaxKind::KT_FOR_STMT
            | SyntaxKind::KT_CATCH_CLAUSE
            | SyntaxKind::KT_ANONYMOUS_FUN_EXPR
            | SyntaxKind::KT_FUN_DECL
            | SyntaxKind::KT_PROPERTY_DECL
            | SyntaxKind::KT_SETTER
            | SyntaxKind::KT_LAMBDA_EXPR
            | SyntaxKind::KT_OBJECT_LITERAL
            | SyntaxKind::KT_CLASS_DECL => {
                let (bound, supertypes) = (self.bound.len(), self.supertypes.len());
                let outer = (self.this_is_class, self.bare_names);
                self.walk_scope(node);
                self.bound.truncate(bound);
                self.supertypes.truncate(supertypes);
                (self.this_is_class, self.bare_names) = outer;
            }
            _ => self.walk_children(node),
        }
    }

    fn walk_children(&mut self, node: &SyntaxNode) {
        for child in node.children() {
            self.walk(&child);
        }
    }

    /// Walk a node that binds names or a receiver for what it holds.
    fn walk_scope(&mut self, node: &SyntaxNode) {
        match node.kind() {
            // A name is bound for the statements after its declaration, and
            // a function or class also within its own.
            SyntaxKind::KT_BLOCK => {
                for statement in node.children() {
                    let names = kt_bound_names(&statement);
                    if statement.kind() == SyntaxKind::KT_PROPERTY_DECL {
                        self.walk(&statement);
                        self.bound.extend(names);
                    } else {
                        self.bound.extend(names);
                        self.walk(&statement);
                    }
                }
            }
            SyntaxKind::KT_WHEN_EXPR => {
                for child in node.children() {
                    self.walk(&child);
                    if child.kind() == SyntaxKind::KT_WHEN_SUBJECT {
                        self.bound
                            .extend(child.children().flat_map(|c| kt_bound_names(&c)));
                    }
                }
            }
            // The loop variable isn't bound in the iterable, which comes
            // right after it.
            SyntaxKind::KT_FOR_STMT => {
                let mut variable = Vec::new();
                for child in node.children() {
                    if child.kind() == SyntaxKind::KT_PARAM {
                        variable = kt_bound_names(&child);
                    } else {
                        self.walk(&child);
                        self.bound.append(&mut variable);
                    }
                }
            }
            SyntaxKind::KT_CLASS_DECL => {
                self.this_is_class = false;
                self.bare_names = false;
                self.walk_children(node);
            }
            SyntaxKind::KT_LAMBDA_EXPR => {
                // Inference determines if a function literal has a receiver
                // and which binding each unqualified read resolves to. A
                // receiverless lambda still reads the initializing instance.
                self.walk_children(node);
            }
            SyntaxKind::KT_OBJECT_LITERAL => {
                for child in node.children() {
                    if child.kind() == SyntaxKind::KT_CLASS_BODY {
                        self.this_is_class = false;
                        self.bound
                            .extend(child.children().flat_map(|c| kt_bound_names(&c)));
                        self.bound.extend(ANY_MEMBERS.map(SmolStr::new_static));
                    }
                    self.walk(&child);
                    // The supertypes' own arguments are outside the object.
                    if child.kind() == SyntaxKind::KT_SUPER_TYPE_LIST {
                        self.supertypes.extend(supertype_nodes(&child));
                    }
                }
            }
            // A function, an accessor, an extension property or a `catch`.
            _ => {
                for child in node.children() {
                    match child.kind() {
                        SyntaxKind::KT_RECEIVER_TYPE => {
                            self.this_is_class = false;
                            self.bare_names = false;
                        }
                        SyntaxKind::KT_PARAM => self.bound.extend(kt_bound_names(&child)),
                        SyntaxKind::KT_PARAM_LIST => self.bound.extend(kt_param_names(&child)),
                        _ => {}
                    }
                    self.walk(&child);
                }
            }
        }
    }

    fn read(&mut self, name: SmolStr, at: SyntaxNode, access: Access) {
        if self.members.contains(&name) {
            self.found.push(InstanceRead {
                name,
                at,
                access,
                supertypes: self.supertypes.clone(),
            });
        }
    }

    /// How `receiver` names the class, if it is a `this` that stands for it.
    fn class_instance(&self, receiver: &SyntaxNode) -> Option<Access> {
        if receiver.kind() != SyntaxKind::KT_THIS_EXPR {
            return None;
        }
        match receiver
            .children()
            .find(|c| c.kind() == SyntaxKind::KT_NAME_REF)
        {
            Some(label) => {
                (kt_ident_of(&label).as_deref() == self.class_name).then_some(Access::LabeledThis)
            }
            None => self.this_is_class.then_some(Access::This),
        }
    }
}

/// The members that every class has.
const ANY_MEMBERS: [&str; 3] = ["equals", "hashCode", "toString"];

/// The type of each supertype in a `KT_SUPER_TYPE_LIST`.
fn supertype_nodes(list: &SyntaxNode) -> impl Iterator<Item = SyntaxNode> {
    list.children()
        .filter(|c| c.kind() == SyntaxKind::KT_DELEGATION_SPECIFIER)
        .filter_map(|specifier| specifier.children().find(is_type))
}

fn is_type(node: &SyntaxNode) -> bool {
    matches!(
        node.kind(),
        SyntaxKind::KT_USER_TYPE | SyntaxKind::KT_NULLABLE_TYPE | SyntaxKind::KT_FUNCTION_TYPE
    )
}

/// Whether an object literal with the supertype `ty` may have a member `name`:
/// one that the supertype has or inherits, one of a companion object that a
/// superclass brings, or any at all when a supertype doesn't resolve.
fn literal_may_inherit(cx: &SemanticContext<'_>, ty: &SyntaxNode, name: &str) -> bool {
    let type_ref = vlie_item_tree::kotlin_type_ref(ty);
    let Some(supertype) = cx.resolve_type_ref_at(ty, &type_ref) else {
        return true;
    };
    let db = cx.db();
    !vlie_inference_bodies::supertypes_resolved(db, cx.view(), supertype)
        || has_member(cx, supertype, name)
        || companions_in_reach(
            cx,
            Some(supertype).filter(|&class| !is_interface(cx, class)),
        )
        .any(|companion| has_member(cx, companion, name))
}

/// Whether `class` or a supertype of it has a member `name`.
fn has_member(cx: &SemanticContext<'_>, class: TypeId<'_>, name: &str) -> bool {
    let file = cx.file().file_id(cx.db());
    !vlie_name_resolution::members_over_type_closure(cx.db(), class, name, file).is_empty()
}

/// `class` and its superclasses, nearest first.
fn superclasses<'a, 'db>(
    cx: &'a SemanticContext<'db>,
    class: Option<TypeId<'db>>,
) -> impl Iterator<Item = TypeId<'db>> + use<'a, 'db> {
    let mut seen = FxHashSet::default();
    std::iter::successors(class, |&class| {
        vlie_name_resolution::resolved_superclass_in(cx.db(), cx.view(), class)
    })
    .take_while(move |&class| seen.insert(class))
}

fn is_interface(cx: &SemanticContext<'_>, class: TypeId<'_>) -> bool {
    cx.type_decl(class).kind(cx.db()).is_interface_like()
}

/// The companion objects whose members are in scope within `class`: its own
/// and those of its superclasses. An interface's isn't inherited.
fn companions_in_reach<'a, 'db>(
    cx: &'a SemanticContext<'db>,
    class: Option<TypeId<'db>>,
) -> impl Iterator<Item = TypeId<'db>> + use<'a, 'db> {
    superclasses(cx, class)
        .filter_map(|class| vlie_declaration_index::companion_type_id_in(cx.db(), cx.view(), class))
}

/// The class that `declaration` declares or, for a local class or an object
/// literal, which has no identity here, the superclass that its header calls.
fn nearest_class<'db>(cx: &SemanticContext<'db>, declaration: &SyntaxNode) -> Option<TypeId<'db>> {
    declared_class(cx, declaration).or_else(|| {
        let header = declaration
            .children()
            .find(|c| c.kind() == SyntaxKind::KT_SUPER_TYPE_LIST)?;
        supertype_nodes(&header).find_map(|ty| {
            let type_ref = vlie_item_tree::kotlin_type_ref(&ty);
            cx.resolve_type_ref_at(&ty, &type_ref)
                .filter(|&class| !is_interface(cx, class))
        })
    })
}

fn is_class_node(node: &SyntaxNode) -> bool {
    matches!(
        node.kind(),
        SyntaxKind::KT_CLASS_DECL | SyntaxKind::KT_OBJECT_DECL | SyntaxKind::KT_OBJECT_LITERAL
    )
}

/// Whether an unlabeled `this` in the constructor arguments of `class` can be
/// another instance: a companion object in reach, the object or the instance
/// around the class, or a receiver of the code that holds it.
fn has_other_this(cx: &SemanticContext<'_>, class: &SyntaxNode) -> bool {
    let mut class = class.clone();
    loop {
        if companions_in_reach(cx, nearest_class(cx, &class))
            .next()
            .is_some()
        {
            return true;
        }
        let mut in_code = false;
        let Some(outer) = class.ancestors().skip(1).find(|around| {
            in_code |= !is_class_node(around)
                && around.kind() != SyntaxKind::KT_CLASS_BODY
                && around.parent().is_some();
            is_class_node(around) || may_have_receiver(around)
        }) else {
            return false;
        };
        let nested =
            outer.kind() == SyntaxKind::KT_CLASS_DECL && !in_code && !has_modifier(&class, "inner");
        if !nested {
            return true;
        }
        class = outer;
    }
}

/// Whether the code in `around` has, or may have, a receiver.
fn may_have_receiver(around: &SyntaxNode) -> bool {
    match around.kind() {
        SyntaxKind::KT_FUN_DECL
        | SyntaxKind::KT_ANONYMOUS_FUN_EXPR
        | SyntaxKind::KT_PROPERTY_DECL => around
            .children()
            .any(|c| c.kind() == SyntaxKind::KT_RECEIVER_TYPE),
        _ => false,
    }
}

/// Whether a bare `name` in the constructor arguments of `class` can mean
/// something other than the member of `class`: a declaration around it, a
/// member of a companion object or a static one of a Java superclass, or what
/// its file imports or its package declares.
fn named_outside(cx: &SemanticContext<'_>, class: &SyntaxNode, name: &str) -> bool {
    let db = cx.db();
    let file = cx.file().file_id(db);
    let enclosing: Vec<_> = class
        .ancestors()
        .skip(1)
        .filter(|a| {
            matches!(
                a.kind(),
                SyntaxKind::KT_CLASS_DECL | SyntaxKind::KT_OBJECT_DECL
            )
        })
        .filter_map(|outer| declared_class(cx, &outer))
        .collect();
    // The class around a companion object has the companion's members too.
    let own = declared_class(cx, class);
    let is_own = |found: &ResolvedName<'_>| matches!(found, ResolvedName::Member { owner, .. } if Some(*owner) == own);
    if !vlie_name_resolution::resolve_name_in_class(
        db,
        &cx.import_map(),
        file,
        &enclosing,
        name,
        vlie_name_resolution::Namespace::Both,
    )
    .iter()
    .all(is_own)
    {
        return true;
    }

    let nearest = nearest_class(cx, class);
    companions_in_reach(cx, nearest).any(|companion| has_member(cx, companion, name))
        || superclasses(cx, nearest)
            .find(|&superclass| {
                vlie_declaration_index::declaring_language(db, cx.view(), superclass)
                    == Some(Language::Java)
            })
            .is_some_and(|superclass| {
                vlie_name_resolution::members_over_type_closure(db, superclass, name, file)
                    .iter()
                    .any(|found| is_static_member(cx, found))
            })
}

/// A class declaration's identity is independent of the body that happens to
/// contain the read, which may be an object literal nested in its arguments.
fn class_identity<'db>(cx: &SemanticContext<'db>, class: &SyntaxNode) -> Option<TypeId<'db>> {
    declared_class(cx, class).or_else(|| {
        cx.body_sites()
            .classes
            .get(&(class.text_range(), class.kind()))
            .copied()
    })
}

#[derive(Default)]
struct AccessSites<'db> {
    addresses: FxHashMap<TextRange, Vec<(FunctionLoc<'db>, ExprId<'db>)>>,
    unresolved_lambdas:
        RefCell<FxHashMap<FunctionLoc<'db>, FxHashSet<vlie_hir_queries::ScopeIdx<'db>>>>,
}

/// Index the source locations of HIR reads once per file revision. A class
/// header, local or anonymous body, or property may lower in more than one
/// body. Keep every address and let its actual resolution answer the read.
fn access_sites<'db>(db: &'db dyn Db, file: SourceFile) -> AccessSites<'db> {
    let mut sites = AccessSites::default();
    for func in vlie_analysis_symbols::navigation::file_bodies(db, file) {
        let body = vlie_hir_queries::function_body(db, func);
        let base = vlie_hir_queries::body_base_offset(db, func);
        for (expr, node) in body.body.exprs.iter() {
            let range = match node {
                Expr::Path(_) => body
                    .source_map
                    .expr_source(expr)
                    .and_then(Option::as_ref)
                    .map(|ptr| ptr.file_range(base)),
                Expr::Call { .. } | Expr::FieldAccess { .. } => {
                    body.source_map.member_name_at(&expr, base)
                }
                _ => None,
            };
            if let Some(range) = range {
                sites.addresses.entry(range).or_default().push((func, expr));
            }
        }
    }
    sites
}

/// Whether the actual lexical or dispatch binding of this read comes from
/// another declaration. A later local or a declaration in a sibling scope
/// cannot be a captured binding; a lambda supplies a receiver only when
/// its expected function type establishes one.
fn resolved_read_elsewhere<'db>(
    cx: &SemanticContext<'db>,
    own: Option<TypeId<'db>>,
    read: &InstanceRead,
    sites: &OnceCell<AccessSites<'db>>,
) -> bool {
    if read.access == Access::LabeledThis {
        return false;
    }
    let db = cx.db();
    let sites = sites.get_or_init(|| access_sites(db, cx.file()));
    let token_range = read
        .at
        .descendants_with_tokens()
        .filter_map(|token| token.into_token())
        .find(|token| token.kind() == SyntaxKind::IDENT)
        .map(|token| token.text_range());
    let written = read.at.text_range();
    let addresses = sites
        .addresses
        .get(&written)
        .or_else(|| token_range.and_then(|range| sites.addresses.get(&range)));
    addresses.into_iter().flatten().any(|&(func, expr)| {
        let body = vlie_hir_queries::function_body(db, func);
        let inferred = vlie_inference_bodies::inference(db, func);
        let scope = body
            .scopes
            .expr_scopes
            .get(&expr)
            .copied()
            .unwrap_or(body.scopes.root);
        // A failed call does not establish a function literal's receiver.
        // A member body of a local or anonymous class inherits that uncertainty
        // from the lexical site where the class was declared.
        if unresolved_lambda_at(sites, func, &body, &inferred, scope) {
            return true;
        }
        let mut enclosing = func;
        while let Some(capture) = vlie_name_resolution::capture_site(db, enclosing) {
            let parent = vlie_inference_bodies::inference(db, capture.owner);
            if unresolved_lambda_at(sites, capture.owner, &capture.body, &parent, capture.scope) {
                return true;
            }
            enclosing = capture.owner;
        }
        if read.access == Access::This {
            if body
                .scopes
                .lambda_scopes(scope)
                .any(|scope| inferred.lambda_receiver(scope).is_some())
            {
                return true;
            }
            let (Expr::FieldAccess { receiver, .. }
            | Expr::Call {
                receiver: Some(receiver),
                ..
            }) = body.body.exprs[expr]
            else {
                return false;
            };
            return own.is_some() && inferred.expr_types.get(receiver).is_some_and(|ty| {
                matches!(ty.kind(db), TypeKind::Applied { base, .. } if Some(*base) != own)
            });
        }
        if inferred.reads_implicit_it(expr) || inferred.constructor_resolution(expr).is_some() {
            return true;
        }
        let def = inferred
            .path_resolutions
            .get(expr)
            .or_else(|| inferred.call_resolutions.get(expr))
            .or_else(|| inferred.field_resolutions.get(expr))
            .or_else(|| inferred.value_callee(expr));
        def.is_some_and(|def| match def.kind {
            DefKind::Local { .. }
            | DefKind::Type(_)
            | DefKind::TypeAlias(_)
            | DefKind::Constructor(_) => true,
            DefKind::Function(member) | DefKind::Property(member) | DefKind::Field(member) => {
                own.is_some_and(|own| member.owner != own)
            }
            _ => false,
        })
    })
}

fn unresolved_lambda_at<'db>(
    sites: &AccessSites<'db>,
    func: FunctionLoc<'db>,
    body: &vlie_hir_queries::BodyWithSourceMap<'db>,
    inferred: &vlie_hir_queries::InferenceResult<'db>,
    scope: vlie_hir_queries::ScopeIdx<'db>,
) -> bool {
    if body.scopes.lambda_scopes(scope).next().is_none() {
        return false;
    }
    let mut unresolved_lambdas = sites.unresolved_lambdas.borrow_mut();
    let unknown = unresolved_lambdas
        .entry(func)
        .or_insert_with(|| inferred.unresolved_call_lambda_scopes(body));
    body.scopes
        .lambda_scopes(scope)
        .any(|scope| unknown.contains(&scope))
}

fn is_static_member(cx: &SemanticContext<'_>, found: &ResolvedName<'_>) -> bool {
    let &ResolvedName::Member {
        owner,
        member_index,
    } = found
    else {
        return false;
    };
    cx.type_decl(owner)
        .member(cx.db(), member_index)
        .is_some_and(|member| member.modifiers.contains(Modifiers::STATIC))
}

/// The name a declaration gives itself, in its `KT_NAME`.
fn kt_declared_name(declaration: &SyntaxNode) -> Option<SmolStr> {
    declaration
        .children()
        .find(|c| c.kind() == SyntaxKind::KT_NAME)
        .and_then(|name| kt_ident_of(&name))
}

/// The names a declaration or a parameter binds: its own, or those of its
/// destructuring components.
fn kt_bound_names(declaration: &SyntaxNode) -> Vec<SmolStr> {
    match declaration
        .children()
        .find(|c| c.kind() == SyntaxKind::KT_DESTRUCTURING_DECL)
    {
        Some(destructuring) => destructuring
            .children()
            .filter(|c| c.kind() == SyntaxKind::KT_DESTRUCTURING_COMPONENT)
            .filter_map(|c| kt_declared_name(&c))
            .collect(),
        None => kt_declared_name(declaration).into_iter().collect(),
    }
}

/// The names of the parameters in a parameter list of a constructor or
/// function.
fn kt_param_names(list: &SyntaxNode) -> Vec<SmolStr> {
    list.children()
        .filter_map(|param| kt_declared_name(&param))
        .collect()
}

/// The first `IDENT` token under a name-bearing node (`KT_NAME` / `KT_NAME_REF`).
fn kt_ident_of(node: &SyntaxNode) -> Option<SmolStr> {
    node.descendants_with_tokens()
        .filter_map(|c| c.into_token())
        .find(|t| t.kind() == SyntaxKind::IDENT)
        .map(|t| SmolStr::new(vlie_parse_queries::identifier_name(t.text())))
}

/// The names of `class_node`'s own instance properties (primary-constructor
/// `val`/`var` parameters and class-body property declarations) and instance
/// member functions declared directly in its body. Excludes companion-object
/// and nested-class members, which live under their own `KT_CLASS_BODY`.
fn kt_instance_member_names(class_node: &SyntaxNode) -> FxHashSet<SmolStr> {
    let properties = kt_primary_param_list(class_node)
        .into_iter()
        .flat_map(|list| list.children())
        .filter(kt_class_param_is_property);
    let members = kt_class_body(class_node)
        .into_iter()
        .flat_map(|body| body.children())
        .filter(|c| {
            matches!(
                c.kind(),
                SyntaxKind::KT_PROPERTY_DECL | SyntaxKind::KT_FUN_DECL
            )
        });
    properties
        .chain(members)
        .filter_map(|member| kt_declared_name(&member))
        .collect()
}

/// Whether a `KT_CLASS_PARAM` carries `val` or `var` (is promoted to a
/// property), as opposed to a plain constructor parameter.
fn kt_class_param_is_property(param: &SyntaxNode) -> bool {
    param
        .children_with_tokens()
        .any(|c| matches!(c.kind(), SyntaxKind::KT_VAL_KW | SyntaxKind::KT_VAR_KW))
}

/// The argument list of the class header's supertype initializer
/// (`class D : Base(args)`), if any supertype has one.
fn kt_header_super_call_args(class_node: &SyntaxNode) -> Option<SyntaxNode> {
    class_node
        .children()
        .find(|c| c.kind() == SyntaxKind::KT_SUPER_TYPE_LIST)?
        .children()
        .find_map(|specifier| kt_call_args(&specifier))
}
