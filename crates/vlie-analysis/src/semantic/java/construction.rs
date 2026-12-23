// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Initialization & construction semantic checks (theme `EJ24`).
//!
//! Structural rules over the class body and constructor bodies — field-initializer
//! ordering, the constructor prologue (statements before the explicit
//! `super()`/`this()` invocation), the `this(...)` delegation graph, and the
//! enum-constructor `super()` prohibition. All are purely syntactic and need no
//! type resolution.

use rustc_hash::FxHashSet;
use smol_str::SmolStr;
use vlie_common::{Diagnostic, DiagnosticKind, SyntaxKind};
use vlie_parser::ast::java::{Block, CallExpr, ExprStmt};
use vlie_parser::{AstNode, SyntaxNode, SyntaxToken};

use crate::semantic::common::source_text;
use crate::semantic::{SemanticCheck, SemanticContext, SemanticVisitor};

// ── shared helpers ───────────────────────────────────────────────────────

/// The member-body of a class or enum declaration (`CLASS_BODY` / `ENUM_BODY`).
fn class_body(decl: &SyntaxNode) -> Option<SyntaxNode> {
    decl.children()
        .find(|c| matches!(c.kind(), SyntaxKind::CLASS_BODY | SyntaxKind::ENUM_BODY))
}

/// The simple identifier of a `NAME` node.
fn name_ident(name: &SyntaxNode) -> Option<SmolStr> {
    name.children_with_tokens()
        .filter_map(|c| c.into_token())
        .find(|t| t.kind() == SyntaxKind::IDENT)
        .map(|t| SmolStr::new(t.text()))
}

/// An instance field: its name, declarator node, and whether it has an `=`
/// initializer. `static` fields are excluded.
struct InstanceField {
    name: SmolStr,
    declarator: SyntaxNode,
    has_init: bool,
}

/// Collect the instance fields of a class body, in declaration order.
fn instance_fields(body: &SyntaxNode) -> Vec<InstanceField> {
    let mut out = Vec::new();
    for field in body
        .children()
        .filter(|c| c.kind() == SyntaxKind::FIELD_DECL)
    {
        if has_kw(&field, SyntaxKind::STATIC_KW) {
            continue;
        }
        for declarator in field
            .children()
            .filter(|c| c.kind() == SyntaxKind::DECLARATOR)
        {
            let Some(name) = declarator
                .children()
                .find(|c| c.kind() == SyntaxKind::NAME)
                .and_then(|n| name_ident(&n))
            else {
                continue;
            };
            let has_init = declarator
                .children_with_tokens()
                .filter_map(|c| c.into_token())
                .any(|t| t.kind() == SyntaxKind::EQ);
            out.push(InstanceField {
                name,
                declarator,
                has_init,
            });
        }
    }
    out
}

/// Whether a declaration's `MODIFIER_LIST` carries `kw`.
fn has_kw(decl: &SyntaxNode, kw: SyntaxKind) -> bool {
    decl.children()
        .find(|c| c.kind() == SyntaxKind::MODIFIER_LIST)
        .map(|ml| {
            ml.children_with_tokens()
                .filter_map(|c| c.into_token())
                .any(|t| t.kind() == kw)
        })
        .unwrap_or(false)
}

/// The `BLOCK` body of a constructor.
fn ctor_body(ctor: &SyntaxNode) -> Option<SyntaxNode> {
    ctor.children().find(|c| c.kind() == SyntaxKind::BLOCK)
}

/// The keyword an explicit constructor invocation calls through.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum Invocation {
    This,
    Super,
}

/// The keyword of the explicit constructor invocation (JLS 8.8.7.1) that the
/// `CALL_EXPR` `call` is, with which constructor it delegates to.
fn constructor_invocation(call: &SyntaxNode) -> Option<(Invocation, SyntaxToken)> {
    let keyword = CallExpr::cast(call.clone())?.constructor_invocation_keyword()?;
    let invocation = if keyword.kind() == SyntaxKind::THIS_KW {
        Invocation::This
    } else {
        Invocation::Super
    };
    Some((invocation, keyword))
}

/// The explicit constructor invocation a statement consists of, if it is one.
fn explicit_invocation(stmt: &SyntaxNode) -> Option<Invocation> {
    let call = ExprStmt::cast(stmt.clone())?.constructor_invocation()?;
    constructor_invocation(call.syntax()).map(|(invocation, _)| invocation)
}

/// The call of the explicit constructor invocation of the constructor body
/// `block`, wherever a prologue puts it.
fn explicit_constructor_call(block: &SyntaxNode) -> Option<CallExpr> {
    Block::cast(block.clone())?
        .explicit_constructor_invocation()?
        .constructor_invocation()
}

/// The statement children of a `BLOCK`.
fn block_statements(block: &SyntaxNode) -> Vec<SyntaxNode> {
    block
        .children()
        .filter(|c| is_statement(c.kind()))
        .collect()
}

fn is_statement(kind: SyntaxKind) -> bool {
    matches!(
        kind,
        SyntaxKind::BLOCK
            | SyntaxKind::EXPR_STMT
            | SyntaxKind::LOCAL_VAR_DECL
            | SyntaxKind::IF_STMT
            | SyntaxKind::WHILE_STMT
            | SyntaxKind::FOR_STMT
            | SyntaxKind::DO_WHILE_STMT
            | SyntaxKind::SWITCH_STMT
            | SyntaxKind::RETURN_STMT
            | SyntaxKind::THROW_STMT
            | SyntaxKind::BREAK_STMT
            | SyntaxKind::CONTINUE_STMT
            | SyntaxKind::SYNCHRONIZED_STMT
            | SyntaxKind::LABELED_STMT
            | SyntaxKind::TRY_STMT
            | SyntaxKind::YIELD_STMT
            | SyntaxKind::ASSERT_STMT
            | SyntaxKind::EMPTY_STMT
    )
}

/// J24007, J24008 and J24009: an explicit constructor invocation stands only
/// as a statement of a constructor's own body, once (JLS 8.8.7, 8.8.7.1).
/// Outside a constructor it is J24007, nested in another statement of one
/// J24008, and after another invocation J24009.
pub struct ConstructorInvocationPlacementCheck;

impl SemanticCheck for ConstructorInvocationPlacementCheck {
    fn name(&self) -> &'static str {
        "ConstructorInvocationPlacementCheck"
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[
            DiagnosticKind::ConstructorCallOutsideConstructor,
            DiagnosticKind::ConstructorCallNotAllowedHere,
            DiagnosticKind::RedundantConstructorInvocation,
        ]
    }

    fn visitor(&self) -> Box<dyn SemanticVisitor> {
        Box::new(ConstructorInvocationPlacementVisitor)
    }
}

struct ConstructorInvocationPlacementVisitor;

impl SemanticVisitor for ConstructorInvocationPlacementVisitor {
    fn interested_kinds(&self) -> &'static [SyntaxKind] {
        &[SyntaxKind::CALL_EXPR]
    }

    fn visit(&mut self, node: &SyntaxNode, _cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
        let Some((invocation, _)) = constructor_invocation(node) else {
            return;
        };
        let keyword = match invocation {
            Invocation::Super => "super",
            Invocation::This => "this",
        };
        // The whole invocation, which holds the `(` javac reports it at.
        let range = node.text_range();
        let Some(owner) = node.ancestors().skip(1).find(|a| {
            matches!(
                a.kind(),
                SyntaxKind::CONSTRUCTOR_DECL
                    | SyntaxKind::METHOD_DECL
                    | SyntaxKind::LAMBDA_EXPR
                    | SyntaxKind::INITIALIZER_BLOCK
                    | SyntaxKind::FIELD_DECL
                    | SyntaxKind::CLASS_BODY
            )
        }) else {
            return;
        };
        let args = [SmolStr::new_inline(keyword)];
        if owner.kind() != SyntaxKind::CONSTRUCTOR_DECL {
            out.push(Diagnostic::with_args(
                DiagnosticKind::ConstructorCallOutsideConstructor,
                range,
                args,
            ));
            return;
        }
        let Some(body) = ctor_body(&owner) else {
            return;
        };
        let stmt = node
            .parent()
            .filter(|p| p.kind() == SyntaxKind::EXPR_STMT && p.parent().as_ref() == Some(&body));
        let Some(stmt) = stmt else {
            out.push(Diagnostic::with_args(
                DiagnosticKind::ConstructorCallNotAllowedHere,
                range,
                args,
            ));
            return;
        };
        let earlier = block_statements(&body)
            .into_iter()
            .take_while(|s| *s != stmt)
            .any(|s| explicit_invocation(&s).is_some());
        if earlier {
            out.push(Diagnostic::new(
                DiagnosticKind::RedundantConstructorInvocation,
                range,
            ));
        }
    }
}

/// The prologue statements of a constructor body, those preceding its explicit
/// `super()`/`this()` invocation, with that invocation. `None` when there is
/// no explicit invocation (the implicit `super()` runs first, so there is no
/// prologue).
fn constructor_prologue(block: &SyntaxNode) -> Option<(Vec<SyntaxNode>, CallExpr)> {
    let call = explicit_constructor_call(block)?;
    let prologue = block_statements(block)
        .into_iter()
        .take_while(|s| Some(s) != call.syntax().parent().as_ref())
        .collect();
    Some((prologue, call))
}

/// Every `NAME_EXPR` value-read in a subtree — excluding call targets and
/// assignment targets — paired with its simple name.
fn value_reads(node: &SyntaxNode) -> Vec<(SmolStr, SyntaxNode)> {
    let mut out = Vec::new();
    collect_value_reads(node, &mut out);
    out
}

/// Recursively collects value-position `NAME_EXPR` reads, not descending into
/// a nested type declaration or an anonymous class body. JLS §8.3.3's
/// forward-reference restriction applies only to a use reached directly from
/// the initializer's own textual flow, in the *same* class being
/// initialized; a reference reached only through a member of a nested or
/// anonymous class — whose methods run later, not as part of this field's
/// own initialization — is explicitly exempt (`RuleChain.outerRule(...)
/// .around((base, description) -> new Statement() { public void evaluate()
/// { /* reads a field declared later in the enclosing class */ } })`,
/// mockito's own JUnit `@Rule` idiom).
fn collect_value_reads(node: &SyntaxNode, out: &mut Vec<(SmolStr, SyntaxNode)>) {
    let mut shadowed = FxHashSet::default();
    collect_value_reads_scoped(node, &mut shadowed, out);
}

fn collect_value_reads_scoped(
    node: &SyntaxNode,
    shadowed: &mut FxHashSet<SmolStr>,
    out: &mut Vec<(SmolStr, SyntaxNode)>,
) {
    if node.kind() == SyntaxKind::NAME_EXPR && !is_call_target(node) && !is_assign_target(node) {
        if let Some(name) = node
            .descendants_with_tokens()
            .filter_map(|c| c.into_token())
            .find(|t| t.kind() == SyntaxKind::IDENT)
            .map(|t| SmolStr::new(t.text()))
            && !shadowed.contains(&name)
        {
            out.push((name, node.clone()));
        }
        return;
    }
    if node.kind() == SyntaxKind::LAMBDA_EXPR {
        let mut inner = shadowed.clone();
        for child in node.children() {
            match child.kind() {
                SyntaxKind::NAME => {
                    if let Some(name) = name_ident(&child) {
                        inner.insert(name);
                    }
                }
                SyntaxKind::PARAM_LIST => {
                    inner.extend(declared_local_names(&child));
                }
                _ => collect_value_reads_scoped(&child, &mut inner, out),
            }
        }
        return;
    }
    if node.kind() == SyntaxKind::BLOCK {
        let mut inner = shadowed.clone();
        for child in node.children() {
            if matches!(
                child.kind(),
                SyntaxKind::CLASS_DECL
                    | SyntaxKind::INTERFACE_DECL
                    | SyntaxKind::ENUM_DECL
                    | SyntaxKind::RECORD_DECL
            ) {
                continue;
            }
            if child.kind() == SyntaxKind::LOCAL_VAR_DECL {
                for decl in child
                    .children()
                    .filter(|c| c.kind() == SyntaxKind::DECLARATOR)
                {
                    // Initializer runs before the declared name shadows later statements.
                    for sub in decl.children().filter(|c| c.kind() != SyntaxKind::NAME) {
                        collect_value_reads_scoped(&sub, &mut inner, out);
                    }
                    if let Some(name) = decl
                        .children()
                        .find(|c| c.kind() == SyntaxKind::NAME)
                        .and_then(|n| name_ident(&n))
                    {
                        inner.insert(name);
                    }
                }
                continue;
            }
            collect_value_reads_scoped(&child, &mut inner, out);
        }
        return;
    }
    if matches!(
        node.kind(),
        SyntaxKind::CATCH_CLAUSE | SyntaxKind::FOR_EACH_STMT | SyntaxKind::FOR_STMT
    ) {
        let mut inner = shadowed.clone();
        for child in node.children() {
            match child.kind() {
                SyntaxKind::NAME => {
                    if let Some(name) = name_ident(&child) {
                        inner.insert(name);
                    }
                }
                SyntaxKind::PARAM => {
                    inner.extend(declared_local_names(&child));
                }
                SyntaxKind::LOCAL_VAR_DECL => {
                    for decl in child
                        .children()
                        .filter(|c| c.kind() == SyntaxKind::DECLARATOR)
                    {
                        for sub in decl.children().filter(|c| c.kind() != SyntaxKind::NAME) {
                            collect_value_reads_scoped(&sub, &mut inner, out);
                        }
                        if let Some(name) = decl
                            .children()
                            .find(|c| c.kind() == SyntaxKind::NAME)
                            .and_then(|n| name_ident(&n))
                        {
                            inner.insert(name);
                        }
                    }
                }
                _ => collect_value_reads_scoped(&child, &mut inner, out),
            }
        }
        return;
    }
    for child in node.children() {
        if matches!(
            child.kind(),
            SyntaxKind::CLASS_DECL
                | SyntaxKind::INTERFACE_DECL
                | SyntaxKind::ENUM_DECL
                | SyntaxKind::RECORD_DECL
        ) || (child.kind() == SyntaxKind::CLASS_BODY && node.kind() == SyntaxKind::NEW_EXPR)
        {
            continue;
        }
        collect_value_reads_scoped(&child, shadowed, out);
    }
}

/// Whether `node` is the callee of a `CALL_EXPR` (a method-name position).
fn is_call_target(node: &SyntaxNode) -> bool {
    node.parent().is_some_and(|p| {
        p.kind() == SyntaxKind::CALL_EXPR && p.children().next().as_ref() == Some(node)
    })
}

/// Whether `node` is the left-hand side of an assignment.
fn is_assign_target(node: &SyntaxNode) -> bool {
    node.parent().is_some_and(|p| {
        p.kind() == SyntaxKind::ASSIGN_EXPR && p.children().next().as_ref() == Some(node)
    })
}

// ── J24001 IllegalFieldReference ─────────────────────────────────────────

/// J24001 — a field initializer that reads a field declared later (forward), or
/// itself (self), in the same class.
pub struct IllegalFieldReferenceCheck;

impl SemanticCheck for IllegalFieldReferenceCheck {
    fn name(&self) -> &'static str {
        "IllegalFieldReferenceCheck"
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::IllegalFieldReference]
    }
    fn visitor(&self) -> Box<dyn SemanticVisitor> {
        Box::new(IllegalFieldReferenceVisitor)
    }
}

struct IllegalFieldReferenceVisitor;

impl SemanticVisitor for IllegalFieldReferenceVisitor {
    fn interested_kinds(&self) -> &'static [SyntaxKind] {
        &[SyntaxKind::CLASS_DECL, SyntaxKind::ENUM_DECL]
    }
    fn visit(&mut self, node: &SyntaxNode, _cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
        let Some(body) = class_body(node) else { return };
        let fields = instance_fields(&body);
        // A read is illegal when it names a field at position >= the field being
        // initialized (forward or self).
        for (i, field) in fields.iter().enumerate() {
            if !field.has_init {
                continue;
            }
            // The initializer is the last expression child of the declarator.
            let Some(init) = field
                .declarator
                .children()
                .filter(|c| c.kind() != SyntaxKind::NAME)
                .last()
            else {
                continue;
            };
            for (name, read) in value_reads(&init) {
                if fields[i..].iter().any(|f| f.name == name) {
                    out.push(Diagnostic::with_args(
                        DiagnosticKind::IllegalFieldReference,
                        read.text_range(),
                        [name],
                    ));
                }
            }
        }
    }

    fn finish(&mut self, cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
        let db = cx.db();
        for func in vlie_hir::file_field_initializers(db, cx.file()) {
            if vlie_hir::is_enum_constant(db, func) {
                enum_constant_forward_references(cx, func, out);
            }
        }
    }
}

/// J24001 for each read, in the arguments of the enum constant whose body is
/// `func`, of a static field of its enum that the constant doesn't follow:
/// a later constant, a static field, which the constants all precede, or the
/// constant itself (JLS 8.3.3, 8.9.2). A constant is a static field its
/// enum initializes in order, so javac's `Attr.checkInit` reports such a
/// read by simple name, and by a qualified name only when the field isn't a
/// constant variable (`isStaticEnumField`), as `E.COUNT` and not `E.LIMIT`
/// for a `static final int LIMIT = 3`. A constant's class body is a class of
/// its own, whose bodies these rules don't reach.
fn enum_constant_forward_references<'db>(
    cx: &SemanticContext<'db>,
    func: vlie_hir::FunctionLoc<'db>,
    out: &mut Vec<Diagnostic>,
) {
    use vlie_hir::{DefKind, Expr};
    let db = cx.db();
    let file_id = func.file(db);
    // An enum constant's creation is a member's body.
    let (Some(loc), Some(own)) = (func.item_loc(db), func.member(db)) else {
        return;
    };
    let tree = vlie_def::queries::item_tree(db, cx.file());
    let fqn = vlie_def::compute_fqn(file_id, tree, loc);
    let enum_class = vlie_salsa::TypeId::new(db, vlie_salsa::DeclOrigin::Source(file_id), fqn);
    let bwsm = vlie_hir::function_body(db, func);
    let inference = vlie_infer::inference(db, func);
    let assigned: Vec<vlie_hir::ExprId<'db>> = bwsm
        .body
        .exprs
        .iter()
        .filter_map(|(_, e)| match e {
            Expr::Assign { target, .. } => Some(*target),
            _ => None,
        })
        .collect();
    let decl = cx.type_decl(enum_class);
    for (id, expr) in bwsm.body.exprs.iter() {
        if assigned.contains(&id) {
            continue;
        }
        let (resolution, simple, name) = match expr {
            Expr::Path(path) => (
                inference.path_resolutions.get(id),
                path.segments.len() == 1,
                path.segments.last().cloned(),
            ),
            Expr::FieldAccess { name, .. } => (
                inference.field_resolutions.get(id),
                false,
                Some(name.clone()),
            ),
            _ => continue,
        };
        let (Some(def), Some(name)) = (resolution, name) else {
            continue;
        };
        let DefKind::Field(member) = def.kind else {
            continue;
        };
        if member.owner != enum_class || member.index < own {
            continue;
        }
        let Some(field) = decl.member(db, member.index) else {
            continue;
        };
        let is_constant_entry = matches!(field.kind, vlie_def::MemberDeclKind::EnumConstant { .. });
        if !is_constant_entry && !field.modifiers.contains(vlie_def::Modifiers::STATIC) {
            continue;
        }
        if !simple
            && !is_constant_entry
            && vlie_resolve::constant::field_constant(db, file_id, enum_class, member.index)
                .is_some()
        {
            continue;
        }
        let Some(range) = bwsm
            .source_map
            .expr_map_back
            .get(id)
            .and_then(|p| p.as_ref())
            .map(|p| p.range)
        else {
            continue;
        };
        out.push(Diagnostic::with_args(
            DiagnosticKind::IllegalFieldReference,
            range,
            [SmolStr::new(name.as_str())],
        ));
    }
}

// ── J24002 / J24003 — constructor prologue ───────────────────────────────

/// J24002 — an instance-field read in the constructor prologue.
pub struct ReferenceBeforeCtorCheck;

impl SemanticCheck for ReferenceBeforeCtorCheck {
    fn name(&self) -> &'static str {
        "ReferenceBeforeCtorCheck"
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[
            DiagnosticKind::ReferenceBeforeConstructorCalled,
            DiagnosticKind::AssignInitializedFieldBeforeConstructor,
            DiagnosticKind::ReturnBeforeConstructorInvocation,
        ]
    }
    fn visitor(&self) -> Box<dyn SemanticVisitor> {
        Box::new(PrologueVisitor)
    }
}

struct PrologueVisitor;

impl SemanticVisitor for PrologueVisitor {
    fn interested_kinds(&self) -> &'static [SyntaxKind] {
        &[SyntaxKind::CLASS_DECL, SyntaxKind::ENUM_DECL]
    }
    fn visit(&mut self, node: &SyntaxNode, cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
        let Some(body) = class_body(node) else { return };
        let fields = instance_fields(&body);
        let initialized: Vec<&SmolStr> = fields
            .iter()
            .filter(|f| f.has_init)
            .map(|f| &f.name)
            .collect();
        let class = crate::semantic::common::qualified_class_ref(node)
            .and_then(|r| vlie_resolve::resolve_type_ref_to_id(cx.db(), &cx.import_map(), &r));
        let class_name = node
            .children()
            .find(|c| c.kind() == SyntaxKind::NAME)
            .and_then(|n| name_ident(&n));

        for ctor in body
            .children()
            .filter(|c| c.kind() == SyntaxKind::CONSTRUCTOR_DECL)
        {
            let Some(block) = ctor_body(&ctor) else {
                continue;
            };
            let Some((prologue, call)) = constructor_prologue(&block) else {
                continue;
            };
            // JLS 8.8.7.1: the prologue and the explicit invocation's own
            // arguments are an early construction context.
            let arguments = call
                .syntax()
                .descendants()
                .find(|n| n.kind() == SyntaxKind::ARG_LIST);
            let early: Vec<SyntaxNode> = prologue.iter().cloned().chain(arguments).collect();
            for part in &early {
                // `this` and `super` are unusable there, except as `this.f`
                // being assigned; `return` may not end the prologue (J24006).
                prologue_instance_uses(part, class_name.as_ref(), false, out);
            }
            // J24002: a use of the instance under construction that names
            // one of its members, decided by resolution.
            if let Some(class) = class {
                let ranges: Vec<rowan::TextRange> = early.iter().map(|n| n.text_range()).collect();
                early_instance_member_uses(cx, class, &block, &ranges, out);
            }
            for stmt in &prologue {
                // J24003: an assignment to an *initialized* field before the
                // invocation.
                for assign in stmt
                    .descendants()
                    .filter(|n| n.kind() == SyntaxKind::ASSIGN_EXPR)
                {
                    let Some(target) = assign.children().next() else {
                        continue;
                    };
                    let Some((fname, fnode)) = assign_field_target(&target) else {
                        continue;
                    };
                    if initialized.iter().any(|f| **f == fname) {
                        let root = assign.ancestors().last().unwrap_or_else(|| assign.clone());
                        out.push(Diagnostic::with_args(
                            DiagnosticKind::AssignInitializedFieldBeforeConstructor,
                            vlie_parser::positioning::member_selection(&root, fnode.text_range()),
                            [fname],
                        ));
                    }
                }
            }
        }
    }
}

/// J24002 for each expression of the constructor whose body is `block`, lying
/// in `ranges`, that uses the instance under construction through one of its
/// members (JLS 8.8.7.1): a name read that resolves to an instance field of
/// `class` or a supertype, an unqualified call that resolves to an instance
/// method of one, and the creation of an inner class whose enclosing instance
/// is the one under construction. A parameter or local named like a field is
/// no such use, and assigning a field is J24003's concern.
fn early_instance_member_uses<'db>(
    cx: &SemanticContext<'db>,
    class: vlie_salsa::TypeId<'db>,
    block: &SyntaxNode,
    ranges: &[rowan::TextRange],
    out: &mut Vec<Diagnostic>,
) {
    use vlie_hir::Expr;
    let db = cx.db();
    let Some(func) = cx.functions().into_iter().find(|f| {
        let bwsm = vlie_hir::function_body(db, *f);
        bwsm.body
            .body_expr
            .and_then(|e| bwsm.source_map.expr_map_back.get(e).cloned().flatten())
            .is_some_and(|p| p.range == block.text_range())
    }) else {
        return;
    };
    let bwsm = vlie_hir::function_body(db, func);
    let inference = vlie_infer::inference(db, func);
    let fim = cx.import_map();
    let root = cx.cst_root();
    let assigned: Vec<vlie_hir::ExprId<'_>> = bwsm
        .body
        .exprs
        .iter()
        .filter_map(|(_, e)| match e {
            Expr::Assign { target, .. } => Some(*target),
            _ => None,
        })
        .collect();
    let mut checker = vlie_infer::SubtypeChecker::new(db, cx.view());
    let applied = |tid| {
        vlie_types::Type::new(
            db,
            vlie_types::TypeKind::Applied {
                base: tid,
                args: Box::new([]),
                outer: None,
            },
            vlie_types::Nullability::NotNull,
        )
    };
    // Whether `owner` is `class` or one of its supertypes, whose instance
    // members are the instance under construction's.
    let mut is_self = |owner: vlie_salsa::TypeId<'db>| {
        owner == class || checker.is_subtype(applied(class), applied(owner))
    };
    // Whether `owner`'s member `index` is an instance field or method.
    let is_instance_member = |owner: vlie_salsa::TypeId<'db>, index: u32, method: bool| {
        if !matches!(
            owner.origin(db),
            vlie_salsa::DeclOrigin::Source(_) | vlie_salsa::DeclOrigin::Bytecode
        ) {
            return false;
        }
        cx.type_decl(owner).member(db, index).is_some_and(|m| {
            let kind_matches = if method {
                matches!(m.kind, vlie_def::MemberDeclKind::Method { .. })
            } else {
                matches!(m.kind, vlie_def::MemberDeclKind::Field { .. })
            };
            kind_matches && !m.modifiers.contains(vlie_def::Modifiers::STATIC)
        })
    };
    for (expr_id, expr) in bwsm.body.exprs.iter() {
        let Some(range) = bwsm
            .source_map
            .expr_map_back
            .get(expr_id)
            .and_then(|p| p.as_ref())
            .map(|p| p.range)
        else {
            continue;
        };
        if !ranges.iter().any(|r| r.contains_range(range)) {
            continue;
        }
        let scope = bwsm
            .scopes
            .expr_scopes
            .get(&expr_id)
            .copied()
            .unwrap_or(bwsm.scopes.root);
        // The first token of `range` spelling `text`: a node's range starts at
        // its leading trivia.
        let token_range = |text: &str| {
            let node = match root.covering_element(range) {
                rowan::NodeOrToken::Node(n) => n,
                rowan::NodeOrToken::Token(t) => t.parent()?,
            };
            node.descendants_with_tokens()
                .filter_map(|e| e.into_token())
                .find(|t| t.text() == text && range.contains_range(t.text_range()))
                .map(|t| t.text_range())
        };
        // An inner class created with no explicit outer instance takes the
        // instance under construction as its enclosing one (JLS 15.9.2).
        if let Expr::New {
            type_ref,
            outer: None,
            ..
        } = expr
        {
            let created = cx.resolve_type_ref_at(block, type_ref);
            let inner_of_this = created.is_some_and(|tid| {
                let decl = cx.type_decl(tid);
                decl.kind(db).is_class_like()
                    && !decl.modifiers(db).contains(vlie_def::Modifiers::STATIC)
                    && matches!(
                        tid.origin(db),
                        vlie_salsa::DeclOrigin::Source(_) | vlie_salsa::DeclOrigin::Bytecode
                    )
                    && vlie_def::enclosing_class_type_id(db, tid).is_some_and(&mut is_self)
            });
            if inner_of_this && let Some(at) = token_range("new") {
                let name = match type_ref {
                    vlie_def::TypeRef::Named { name, .. } => SmolStr::new(name.as_str()),
                    _ => SmolStr::new("new"),
                };
                out.push(Diagnostic::with_args(
                    DiagnosticKind::ReferenceBeforeConstructorCalled,
                    at,
                    [name],
                ));
            }
            continue;
        }
        let (name, method) = match expr {
            Expr::Path(path) if path.segments.len() == 1 && !assigned.contains(&expr_id) => {
                (path.segments[0].clone(), false)
            }
            Expr::Call {
                receiver: None,
                method_name,
                ..
            } => (method_name.clone(), true),
            _ => continue,
        };
        // A call uses the method overload resolution selected, so a static
        // overload beside an instance one of the name is no use of the
        // instance (JLS 15.12.3), as error-prone's `this(canonicalName(..))`
        // calls the static `canonicalName(String, BugPattern)`.
        let (owner, member_index) = if method {
            let Some(def) = inference.call_resolutions.get(expr_id) else {
                continue;
            };
            let vlie_hir::DefKind::Function(member) = &def.kind else {
                continue;
            };
            (member.owner, member.index)
        } else {
            let resolved = vlie_resolve::resolve_name_in_body(
                db,
                &fim,
                func,
                &bwsm,
                scope,
                name.as_str(),
                vlie_resolve::Namespace::Value,
                &vlie_infer::InferredSupertypes,
            );
            let Some(&vlie_resolve::ResolvedName::Member {
                owner,
                member_index,
            }) = resolved.first()
            else {
                continue;
            };
            (owner, member_index)
        };
        if is_instance_member(owner, member_index, method)
            && is_self(owner)
            && let Some(at) = token_range(name.as_str())
        {
            out.push(Diagnostic::with_args(
                DiagnosticKind::ReferenceBeforeConstructorCalled,
                at,
                [name],
            ));
        }
    }
}

/// Reports each use of the instance under construction, and each `return`,
/// in a prologue statement: `this` other than a field-assignment target and
/// `Outer.this`, and `super`. Nested and anonymous class bodies run later and
/// are skipped, and a `return` inside a lambda ends the lambda, not the
/// constructor.
fn prologue_instance_uses(
    node: &SyntaxNode,
    class_name: Option<&SmolStr>,
    in_lambda: bool,
    out: &mut Vec<Diagnostic>,
) {
    use SyntaxKind::*;
    match node.kind() {
        RETURN_STMT if !in_lambda => {
            out.push(Diagnostic::new(
                DiagnosticKind::ReturnBeforeConstructorInvocation,
                node.text_range(),
            ));
        }
        THIS_EXPR | SUPER_EXPR => {
            // `X.this` parses with its qualifier as the node's first child
            // expression; it names the instance under construction only when
            // `X` is the class itself, not a class enclosing it (JLS 15.8.4).
            let qualifier = node.children().next().and_then(|q| {
                q.descendants_with_tokens()
                    .filter_map(|t| t.into_token())
                    .filter(|t| t.kind() == IDENT)
                    .last()
                    .map(|t| SmolStr::new(t.text()))
            });
            let other_instance = qualifier.as_ref().is_some_and(|q| Some(q) != class_name);
            let assigned_field = node.kind() == THIS_EXPR
                && node
                    .parent()
                    .is_some_and(|p| p.kind() == FIELD_ACCESS_EXPR && is_assign_target(&p));
            if !other_instance && !assigned_field {
                let word = if node.kind() == THIS_EXPR {
                    "this"
                } else {
                    "super"
                };
                out.push(Diagnostic::with_args(
                    DiagnosticKind::ReferenceBeforeConstructorCalled,
                    node.text_range(),
                    [SmolStr::new(word)],
                ));
            }
        }
        _ => {}
    }
    for child in node.children() {
        if matches!(
            child.kind(),
            CLASS_DECL | INTERFACE_DECL | ENUM_DECL | RECORD_DECL
        ) || (child.kind() == CLASS_BODY && node.kind() == NEW_EXPR)
        {
            continue;
        }
        let in_lambda = in_lambda || child.kind() == LAMBDA_EXPR;
        prologue_instance_uses(&child, class_name, in_lambda, out);
    }
}

/// The `(field name, node)` an assignment writes to, when the target is `this.F`
/// or a bare field name `F`.
fn assign_field_target(target: &SyntaxNode) -> Option<(SmolStr, SyntaxNode)> {
    match target.kind() {
        // `this.F`
        SyntaxKind::FIELD_ACCESS_EXPR => {
            let recv = target.children().next()?;
            if recv.kind() != SyntaxKind::THIS_EXPR {
                return None;
            }
            let nr = target
                .children()
                .find(|c| c.kind() == SyntaxKind::NAME_REF)?;
            let name = nr
                .children_with_tokens()
                .filter_map(|c| c.into_token())
                .find(|t| t.kind() == SyntaxKind::IDENT)
                .map(|t| SmolStr::new(t.text()))?;
            Some((name, nr))
        }
        // bare `F`
        SyntaxKind::NAME_EXPR => {
            let name = target
                .descendants_with_tokens()
                .filter_map(|c| c.into_token())
                .find(|t| t.kind() == SyntaxKind::IDENT)
                .map(|t| SmolStr::new(t.text()))?;
            Some((name, target.clone()))
        }
        _ => None,
    }
}

// J24003 (`AssignInitializedFieldBeforeConstructor`) is emitted by
// [`PrologueVisitor`] above, alongside J24002 — both are prologue facts.

// ── J24004 RecursiveConstructorInvocation ────────────────────────────────

/// J24004 — a `this(...)` delegation chain that forms a cycle.
pub struct RecursiveConstructorCheck;

impl SemanticCheck for RecursiveConstructorCheck {
    fn name(&self) -> &'static str {
        "RecursiveConstructorCheck"
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::RecursiveConstructorInvocation]
    }
    fn visitor(&self) -> Box<dyn SemanticVisitor> {
        Box::new(RecursiveConstructorVisitor)
    }
}

struct RecursiveConstructorVisitor;

impl SemanticVisitor for RecursiveConstructorVisitor {
    fn interested_kinds(&self) -> &'static [SyntaxKind] {
        &[SyntaxKind::CLASS_DECL, SyntaxKind::ENUM_DECL]
    }
    fn visit(&mut self, node: &SyntaxNode, _cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
        let Some(body) = class_body(node) else { return };
        let ctors: Vec<SyntaxNode> = body
            .children()
            .filter(|c| c.kind() == SyntaxKind::CONSTRUCTOR_DECL)
            .collect();
        if ctors.is_empty() {
            return;
        }
        // Arity and varargs flag of each constructor's parameter list.
        let arities: Vec<(usize, bool)> = ctors.iter().map(param_arity).collect();

        // Delegation edge: ctor i → the constructor whose arity (fixed or
        // varargs) matches its `this(...)` argument count, only when that
        // target is unique.
        let mut edge: Vec<Option<usize>> = Vec::with_capacity(ctors.len());
        let mut this_call: Vec<Option<SyntaxNode>> = Vec::with_capacity(ctors.len());
        for ctor in &ctors {
            let (target_arity, call_node) = this_delegation(ctor);
            let dst = target_arity.and_then(|a| {
                let matches: Vec<usize> = (0..arities.len())
                    .filter(|&j| {
                        let (count, varargs) = arities[j];
                        if varargs && count > 0 {
                            a >= count - 1
                        } else {
                            count == a
                        }
                    })
                    .collect();
                (matches.len() == 1).then(|| matches[0])
            });
            edge.push(dst);
            this_call.push(call_node);
        }

        // Walk each delegation chain in declaration order, as javac does, and
        // report a cycle once (REQ-5153): at the `this(...)` that reaches a
        // constructor the walk already holds. A constructor the walk has
        // passed is settled, so a later walk through it stops there.
        let mut settled = vec![false; ctors.len()];
        for start in 0..ctors.len() {
            let mut held = vec![false; ctors.len()];
            let mut path: Vec<usize> = Vec::new();
            let mut cur = Some(start);
            while let Some(c) = cur {
                if settled[c] {
                    break;
                }
                if held[c] {
                    if let Some(call) = path.last().and_then(|&caller| this_call[caller].as_ref()) {
                        out.push(Diagnostic::new(
                            DiagnosticKind::RecursiveConstructorInvocation,
                            call.text_range(),
                        ));
                    }
                    break;
                }
                held[c] = true;
                path.push(c);
                cur = edge[c];
            }
            for c in path {
                settled[c] = true;
            }
        }
    }
}

/// The `(parameter count, is_varargs)` of a constructor's `PARAM_LIST`.
fn param_arity(ctor: &SyntaxNode) -> (usize, bool) {
    ctor.children()
        .find(|c| c.kind() == SyntaxKind::PARAM_LIST)
        .map(|pl| {
            let params: Vec<SyntaxNode> = pl
                .children()
                .filter(|c| c.kind() == SyntaxKind::PARAM)
                .collect();
            let varargs = params.last().is_some_and(|last| {
                last.children_with_tokens()
                    .any(|e| e.kind() == SyntaxKind::ELLIPSIS)
            });
            (params.len(), varargs)
        })
        .unwrap_or((0, false))
}

/// The `(this(...) argument count, call node)` of a constructor's explicit
/// `this(...)` delegation, if any.
fn this_delegation(ctor: &SyntaxNode) -> (Option<usize>, Option<SyntaxNode>) {
    let Some(block) = ctor_body(ctor) else {
        return (None, None);
    };
    let Some(call) = explicit_constructor_call(&block)
        .filter(|c| constructor_invocation(c.syntax()).map(|(i, _)| i) == Some(Invocation::This))
    else {
        return (None, None);
    };
    let argc = call
        .syntax()
        .children()
        .find(|n| n.kind() == SyntaxKind::ARG_LIST)
        .map(|al| al.children().count());
    (argc, Some(call.syntax().clone()))
}

// ── J24005 SuperCallInEnumConstructor ────────────────────────────────────

/// J24005 — a `super(...)` call inside an enum constructor.
pub struct SuperInEnumCtorCheck;

impl SemanticCheck for SuperInEnumCtorCheck {
    fn name(&self) -> &'static str {
        "SuperInEnumCtorCheck"
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::SuperCallInEnumConstructor]
    }
    fn visitor(&self) -> Box<dyn SemanticVisitor> {
        Box::new(SuperInEnumCtorVisitor)
    }
}

struct SuperInEnumCtorVisitor;

impl SemanticVisitor for SuperInEnumCtorVisitor {
    fn interested_kinds(&self) -> &'static [SyntaxKind] {
        &[SyntaxKind::ENUM_DECL]
    }
    fn visit(&mut self, node: &SyntaxNode, _cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
        let Some(body) = class_body(node) else { return };
        for ctor in body
            .children()
            .filter(|c| c.kind() == SyntaxKind::CONSTRUCTOR_DECL)
        {
            let Some(block) = ctor_body(&ctor) else {
                continue;
            };
            if let Some(call) = explicit_constructor_call(&block)
                && constructor_invocation(call.syntax()).map(|(i, _)| i) == Some(Invocation::Super)
            {
                out.push(Diagnostic::new(
                    DiagnosticKind::SuperCallInEnumConstructor,
                    call.syntax().text_range(),
                ));
            }
        }
    }
}

// ── J24014 SuperCallInObject ─────────────────────────────────────────────

/// J24014 — `super(...)` in a constructor of the class that is the
/// platform's `java.lang.Object`: javac's `Attr.visitApply` reports
/// `no.superclass` at the `super` keyword when the enclosing class is
/// `syms.objectType`. A source `java.lang.Object` is that class when the
/// compilation has no modules, below release 9, or when the file belongs to
/// `java.base`, patched into it or compiled as its source; anywhere else it
/// is a class of another module, and its `super()` calls the real `Object`.
pub struct SuperCallInObjectCheck;

impl SemanticCheck for SuperCallInObjectCheck {
    fn name(&self) -> &'static str {
        "SuperCallInObjectCheck"
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::SuperCallInObject]
    }

    fn visitor(&self) -> Box<dyn SemanticVisitor> {
        Box::new(SuperCallInObjectVisitor)
    }
}

struct SuperCallInObjectVisitor;

impl SemanticVisitor for SuperCallInObjectVisitor {
    fn interested_kinds(&self) -> &'static [SyntaxKind] {
        &[SyntaxKind::CLASS_DECL]
    }

    fn visit(&mut self, node: &SyntaxNode, cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
        let top_level = node
            .parent()
            .is_some_and(|p| p.kind() == SyntaxKind::SOURCE_FILE);
        let named_object = node
            .children()
            .find(|c| c.kind() == SyntaxKind::NAME)
            .and_then(|n| name_ident(&n))
            .is_some_and(|n| n == "Object");
        if !top_level || !named_object {
            return;
        }
        let Some(root) = node.ancestors().last() else {
            return;
        };
        if crate::module_graph::file_package(&root).as_deref() != Some("java.lang") {
            return;
        }
        let db = cx.db();
        let release = vlie_salsa::resolve_target_versions(db, cx.file().file_id(db)).java;
        let platform_object = release.0 < 9
            || crate::module_graph::file_module(db, cx.file()).as_deref() == Some("java.base");
        if !platform_object {
            return;
        }
        let Some(body) = class_body(node) else { return };
        for ctor in body
            .children()
            .filter(|c| c.kind() == SyntaxKind::CONSTRUCTOR_DECL)
        {
            let Some(block) = ctor_body(&ctor) else {
                continue;
            };
            if let Some(call) = explicit_constructor_call(&block)
                && let Some((Invocation::Super, keyword)) = constructor_invocation(call.syntax())
            {
                out.push(Diagnostic::new(
                    DiagnosticKind::SuperCallInObject,
                    keyword.text_range(),
                ));
            }
        }
    }
}

// ── J24012 QualifiedForwardReference ─────────────────────────────────────

/// A field of a class body in declaration order: its name, whether it is
/// static, and its position among the body's initializers.
struct OrderedField {
    name: SmolStr,
    is_static: bool,
    position: usize,
}

/// An initializer of a class body: a field's initializer expression or an
/// initializer block, with its position and whether it runs in the static
/// initialization.
struct OrderedInitializer {
    node: SyntaxNode,
    is_static: bool,
    position: usize,
}

/// The fields and initializers of the type declaration `decl`, numbered in
/// the order they run. A field shares its position with its own initializer,
/// so a read at the same position is a self-reference. An interface's fields
/// are static (JLS 9.3).
fn ordered_initializers(decl: &SyntaxNode) -> (Vec<OrderedField>, Vec<OrderedInitializer>) {
    let mut fields = Vec::new();
    let mut initializers = Vec::new();
    let Some(body) = class_body(decl) else {
        return (fields, initializers);
    };
    let interface = decl.kind() == SyntaxKind::INTERFACE_DECL;
    let mut position = 0;
    for member in body.children() {
        match member.kind() {
            SyntaxKind::FIELD_DECL => {
                let is_static = interface || has_kw(&member, SyntaxKind::STATIC_KW);
                for declarator in member
                    .children()
                    .filter(|c| c.kind() == SyntaxKind::DECLARATOR)
                {
                    position += 1;
                    if let Some(name) = declarator
                        .children()
                        .find(|c| c.kind() == SyntaxKind::NAME)
                        .and_then(|n| name_ident(&n))
                    {
                        fields.push(OrderedField {
                            name,
                            is_static,
                            position,
                        });
                    }
                    let has_init = declarator
                        .children_with_tokens()
                        .any(|t| t.kind() == SyntaxKind::EQ);
                    if has_init
                        && let Some(init) = declarator
                            .children()
                            .filter(|c| c.kind() != SyntaxKind::NAME)
                            .last()
                    {
                        initializers.push(OrderedInitializer {
                            node: init,
                            is_static,
                            position,
                        });
                    }
                }
            }
            SyntaxKind::INITIALIZER_BLOCK => {
                // No field shares a block's position, so a block reads no
                // field as itself.
                position += 1;
                let is_static = member
                    .children_with_tokens()
                    .any(|t| t.kind() == SyntaxKind::STATIC_KW);
                initializers.push(OrderedInitializer {
                    node: member,
                    is_static,
                    position,
                });
            }
            _ => {}
        }
    }
    (fields, initializers)
}

/// The field accesses under `node` that the initializer it belongs to
/// evaluates as part of the class's own initialization: a nested type
/// declaration and an anonymous class body run later and are left out, and
/// a lambda body is kept, as javac keeps it. The target of a simple
/// assignment is no read.
fn initializer_field_accesses(node: &SyntaxNode, out: &mut Vec<SyntaxNode>) {
    for child in node.children() {
        if matches!(
            child.kind(),
            SyntaxKind::CLASS_DECL
                | SyntaxKind::INTERFACE_DECL
                | SyntaxKind::ENUM_DECL
                | SyntaxKind::RECORD_DECL
                | SyntaxKind::ANNOTATION_DECL
        ) || (child.kind() == SyntaxKind::CLASS_BODY && node.kind() == SyntaxKind::NEW_EXPR)
        {
            continue;
        }
        if child.kind() == SyntaxKind::FIELD_ACCESS_EXPR && !is_simple_assign_target(&child) {
            out.push(child.clone());
        }
        initializer_field_accesses(&child, out);
    }
}

/// Whether `node` is the target of a simple `=` assignment.
fn is_simple_assign_target(node: &SyntaxNode) -> bool {
    node.parent().is_some_and(|p| {
        p.kind() == SyntaxKind::ASSIGN_EXPR
            && p.children().next().as_ref() == Some(node)
            && p.children_with_tokens().any(|t| t.kind() == SyntaxKind::EQ)
    })
}

/// The expression `expr` is once its parentheses are taken off.
fn strip_parens(expr: SyntaxNode) -> SyntaxNode {
    let mut expr = expr;
    while expr.kind() == SyntaxKind::PAREN_EXPR {
        let Some(inner) = expr.children().next() else {
            break;
        };
        expr = inner;
    }
    expr
}

/// Whether the receiver of a field access names the class `class_name` the
/// way a static read of its field does, `C.f`, or the way an instance read
/// does, `this.f` or `C.this.f`.
fn receiver_names_own_class(receiver: &SyntaxNode, class_name: &str, is_static: bool) -> bool {
    let receiver = strip_parens(receiver.clone());
    if is_static {
        return receiver.kind() == SyntaxKind::NAME_EXPR && source_text(&receiver) == class_name;
    }
    if receiver.kind() != SyntaxKind::THIS_EXPR {
        return false;
    }
    match receiver
        .children()
        .find(|c| c.kind() == SyntaxKind::NAME_REF)
    {
        None => true,
        Some(qualifier) => source_text(&qualifier) == class_name,
    }
}

/// The simple name a field access selects.
fn selected_name(access: &SyntaxNode) -> Option<SmolStr> {
    access
        .children()
        .filter(|c| c.kind() == SyntaxKind::NAME_REF)
        .last()
        .and_then(|n| name_ident(&n))
}

/// J24012 — with javac's hidden `-XDuseBeforeDeclarationWarning`, a field
/// read through a qualified name — `C.f` for a static field, `this.f` or
/// `C.this.f` for an instance one — by an initializer of `C` of the same
/// kind that runs before `f` is initialized, or by `f`'s own initializer.
/// JLS 8.3.3 restricts only the simple name, which is J24001, so the
/// qualified read compiles and sees the field's default value.
pub struct QualifiedForwardReferenceCheck;

impl SemanticCheck for QualifiedForwardReferenceCheck {
    fn name(&self) -> &'static str {
        "QualifiedForwardReferenceCheck"
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[
            DiagnosticKind::QualifiedForwardReference,
            DiagnosticKind::QualifiedSelfReference,
        ]
    }

    fn visitor(&self) -> Box<dyn SemanticVisitor> {
        Box::new(QualifiedForwardReferenceVisitor)
    }
}

struct QualifiedForwardReferenceVisitor;

impl SemanticVisitor for QualifiedForwardReferenceVisitor {
    fn interested_kinds(&self) -> &'static [SyntaxKind] {
        &[
            SyntaxKind::CLASS_DECL,
            SyntaxKind::ENUM_DECL,
            SyntaxKind::INTERFACE_DECL,
            SyntaxKind::RECORD_DECL,
        ]
    }

    fn visit(&mut self, node: &SyntaxNode, cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
        let forward = cx.check_enabled(DiagnosticKind::QualifiedForwardReference);
        let own = cx.check_enabled(DiagnosticKind::QualifiedSelfReference);
        if !forward && !own {
            return;
        }
        if forward {
            vlie_common::counters::record_check(DiagnosticKind::QualifiedForwardReference);
        }
        if own {
            vlie_common::counters::record_check(DiagnosticKind::QualifiedSelfReference);
        }
        let Some(class_name) = node
            .children()
            .find(|c| c.kind() == SyntaxKind::NAME)
            .and_then(|n| name_ident(&n))
        else {
            return;
        };
        let (fields, initializers) = ordered_initializers(node);
        for init in &initializers {
            let mut accesses = Vec::new();
            if init.node.kind() == SyntaxKind::FIELD_ACCESS_EXPR
                && !is_simple_assign_target(&init.node)
            {
                accesses.push(init.node.clone());
            }
            initializer_field_accesses(&init.node, &mut accesses);
            for access in accesses {
                let Some(receiver) = access.children().next() else {
                    continue;
                };
                if !receiver_names_own_class(&receiver, &class_name, init.is_static) {
                    continue;
                }
                let Some(name) = selected_name(&access) else {
                    continue;
                };
                let Some(field) = fields
                    .iter()
                    .find(|f| f.name == name && f.is_static == init.is_static)
                else {
                    continue;
                };
                if field.position < init.position {
                    continue;
                }
                let root = access.ancestors().last().unwrap_or_else(|| access.clone());
                let at = access
                    .children()
                    .filter(|c| c.kind() == SyntaxKind::NAME_REF)
                    .last()
                    .map_or_else(
                        || access.text_range(),
                        |n| vlie_parser::positioning::member_selection(&root, n.text_range()),
                    );
                let kind = if field.position == init.position {
                    DiagnosticKind::QualifiedSelfReference
                } else {
                    DiagnosticKind::QualifiedForwardReference
                };
                if cx.check_enabled(kind) {
                    out.push(Diagnostic::with_args(kind, at, [name]));
                }
            }
        }
    }
}

// ── J24013 IllegalEnumStaticReference ────────────────────────────────────

/// The static fields of an enum declaration that aren't constant variables:
/// its constants and every static field but a `final` one of a primitive
/// type or `String` with an initializer, which is read as a constant (JLS
/// 4.12.4). A field the reading treats as a constant when it isn't one is
/// only a missed report.
fn enum_static_non_constants(body: &SyntaxNode) -> Vec<SmolStr> {
    let mut names = Vec::new();
    for member in body.children() {
        match member.kind() {
            SyntaxKind::ENUM_CONSTANT => {
                if let Some(name) = member
                    .children()
                    .find(|c| c.kind() == SyntaxKind::NAME)
                    .and_then(|n| name_ident(&n))
                {
                    names.push(name);
                }
            }
            SyntaxKind::FIELD_DECL if has_kw(&member, SyntaxKind::STATIC_KW) => {
                let constant_type = member.children().any(|c| {
                    c.kind() == SyntaxKind::PRIMITIVE_TYPE
                        || (c.kind() == SyntaxKind::CLASS_TYPE
                            && matches!(source_text(&c).as_str(), "String" | "java.lang.String"))
                });
                let is_final = has_kw(&member, SyntaxKind::FINAL_KW);
                for declarator in member
                    .children()
                    .filter(|c| c.kind() == SyntaxKind::DECLARATOR)
                {
                    let has_init = declarator
                        .children_with_tokens()
                        .any(|t| t.kind() == SyntaxKind::EQ);
                    let has_dims = declarator
                        .children()
                        .any(|c| c.kind() == SyntaxKind::DIMENSIONS);
                    if is_final && constant_type && has_init && !has_dims {
                        continue;
                    }
                    if let Some(name) = declarator
                        .children()
                        .find(|c| c.kind() == SyntaxKind::NAME)
                        .and_then(|n| name_ident(&n))
                    {
                        names.push(name);
                    }
                }
            }
            _ => {}
        }
    }
    names
}

/// The code an enum runs as part of creating each instance: its
/// constructors, its instance initializer blocks and instance field
/// initializers, and those of each constant's class body.
fn enum_instance_contexts(body: &SyntaxNode, out: &mut Vec<SyntaxNode>) {
    for member in body.children() {
        match member.kind() {
            SyntaxKind::CONSTRUCTOR_DECL => out.extend(ctor_body(&member)),
            SyntaxKind::INITIALIZER_BLOCK
                if !member
                    .children_with_tokens()
                    .any(|t| t.kind() == SyntaxKind::STATIC_KW) =>
            {
                out.push(member);
            }
            SyntaxKind::FIELD_DECL if !has_kw(&member, SyntaxKind::STATIC_KW) => {
                out.extend(
                    member
                        .children()
                        .filter(|c| c.kind() == SyntaxKind::DECLARATOR),
                );
            }
            SyntaxKind::ENUM_CONSTANT => {
                if let Some(constant_body) = member
                    .children()
                    .find(|c| c.kind() == SyntaxKind::CLASS_BODY)
                {
                    enum_instance_contexts(&constant_body, out);
                }
            }
            _ => {}
        }
    }
}

/// The names `context` declares as locals, parameters or pattern bindings,
/// any of which shadows a field of that name; a read of such a name is left
/// alone.
fn declared_local_names(context: &SyntaxNode) -> Vec<SmolStr> {
    context
        .descendants()
        .filter(|d| {
            matches!(
                d.kind(),
                SyntaxKind::PARAM
                    | SyntaxKind::LOCAL_VAR_DECL
                    | SyntaxKind::DECLARATOR
                    | SyntaxKind::TYPE_PATTERN
                    | SyntaxKind::CATCH_CLAUSE
            )
        })
        .filter(|d| {
            // A field declarator names a field, not a local.
            d.kind() != SyntaxKind::DECLARATOR
                || d.parent()
                    .is_some_and(|p| p.kind() != SyntaxKind::FIELD_DECL)
        })
        .flat_map(|d| {
            d.children()
                .filter(|c| c.kind() == SyntaxKind::NAME)
                .filter_map(|n| name_ident(&n))
                .collect::<Vec<_>>()
        })
        .collect()
}

/// The reads under `node` of a name in `targets`, by its simple name or
/// qualified by the enum's name `enum_name`, that the instance creation
/// evaluates: a nested type, an anonymous class body and a method run later
/// and are left out, a lambda body is kept.
fn enum_static_reads(
    node: &SyntaxNode,
    enum_name: &str,
    targets: &[SmolStr],
    out: &mut Vec<(SmolStr, SyntaxNode)>,
) {
    for child in node.children() {
        if matches!(
            child.kind(),
            SyntaxKind::CLASS_DECL
                | SyntaxKind::INTERFACE_DECL
                | SyntaxKind::ENUM_DECL
                | SyntaxKind::RECORD_DECL
                | SyntaxKind::ANNOTATION_DECL
                | SyntaxKind::METHOD_DECL
        ) || (child.kind() == SyntaxKind::CLASS_BODY && node.kind() == SyntaxKind::NEW_EXPR)
        {
            continue;
        }
        match child.kind() {
            SyntaxKind::NAME_EXPR if !is_call_target(&child) => {
                let name = SmolStr::new(source_text(&child));
                if targets.contains(&name) && !is_field_access_receiver(&child) {
                    out.push((name, child.clone()));
                }
                continue;
            }
            SyntaxKind::FIELD_ACCESS_EXPR => {
                let receiver = child.children().next().map(strip_parens);
                if let Some(receiver) = receiver
                    && receiver.kind() == SyntaxKind::NAME_EXPR
                    && source_text(&receiver) == enum_name
                    && let Some(name) = selected_name(&child)
                    && targets.contains(&name)
                    && let Some(at) = child
                        .children()
                        .filter(|c| c.kind() == SyntaxKind::NAME_REF)
                        .last()
                {
                    out.push((name, at));
                    continue;
                }
            }
            _ => {}
        }
        enum_static_reads(&child, enum_name, targets, out);
    }
}

/// Whether the name expression `node` is the receiver of a field access or
/// call, where it may name a type or package rather than a field.
fn is_field_access_receiver(node: &SyntaxNode) -> bool {
    node.parent().is_some_and(|p| {
        p.kind() == SyntaxKind::FIELD_ACCESS_EXPR && p.children().next().as_ref() == Some(node)
    })
}

/// J24013 — an enum's constructor, instance initializer or instance field
/// initializer, or one of a constant's class body, reads a static field of
/// the enum that isn't a constant variable, by its simple name or through
/// the enum's name (JLS 8.9.2). The constants are created while the enum
/// is still being initialized, so such a field has no value yet.
pub struct IllegalEnumStaticReferenceCheck;

impl SemanticCheck for IllegalEnumStaticReferenceCheck {
    fn name(&self) -> &'static str {
        "IllegalEnumStaticReferenceCheck"
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::IllegalEnumStaticReference]
    }

    fn visitor(&self) -> Box<dyn SemanticVisitor> {
        Box::new(IllegalEnumStaticReferenceVisitor)
    }
}

struct IllegalEnumStaticReferenceVisitor;

impl SemanticVisitor for IllegalEnumStaticReferenceVisitor {
    fn interested_kinds(&self) -> &'static [SyntaxKind] {
        &[SyntaxKind::ENUM_DECL]
    }

    fn visit(&mut self, node: &SyntaxNode, _cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
        let Some(body) = class_body(node) else { return };
        let Some(enum_name) = node
            .children()
            .find(|c| c.kind() == SyntaxKind::NAME)
            .and_then(|n| name_ident(&n))
        else {
            return;
        };
        let targets = enum_static_non_constants(&body);
        if targets.is_empty() {
            return;
        }
        let mut contexts = Vec::new();
        enum_instance_contexts(&body, &mut contexts);
        for context in contexts {
            let mut locals = declared_local_names(&context);
            if context.kind() == SyntaxKind::BLOCK
                && let Some(ctor) = context
                    .parent()
                    .filter(|p| p.kind() == SyntaxKind::CONSTRUCTOR_DECL)
                && let Some(param_list) =
                    ctor.children().find(|c| c.kind() == SyntaxKind::PARAM_LIST)
            {
                locals.extend(declared_local_names(&param_list));
            }
            let mut reads = Vec::new();
            enum_static_reads(&context, &enum_name, &targets, &mut reads);
            for (name, at) in reads {
                if locals.contains(&name) && at.kind() == SyntaxKind::NAME_EXPR {
                    continue;
                }
                // A read through the enum's name is a member selection, which
                // javac reports at its `.`.
                let range = if at.kind() == SyntaxKind::NAME_REF {
                    let root = at.ancestors().last().unwrap_or_else(|| at.clone());
                    vlie_parser::positioning::member_selection(&root, at.text_range())
                } else {
                    at.text_range()
                };
                out.push(Diagnostic::with_args(
                    DiagnosticKind::IllegalEnumStaticReference,
                    range,
                    [name],
                ));
            }
        }
    }
}
