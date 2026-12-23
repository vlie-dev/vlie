// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! J24011 `PossibleThisEscape`: a constructor of a class a subclass in
//! another compilation unit can extend hands the object under construction
//! to code that subclass can supply, before the subclass's own constructor
//! has run. javac reports it in its `this-escape` lint category, off by
//! default.
//!
//! The analysis scope is the top-level class: its constructors, field
//! initializers and the private, static and final methods and non-public
//! constructors they reach inside it are followed, and a leak is the first
//! point where the object can reach code outside that scope or an
//! overridable method. Each unit, a constructor body or a field
//! initializer, reports at most once, at the leak whose innermost point
//! comes first in the source, with a related location for each followed
//! call down to it.

use std::sync::Arc;

use rustc_hash::{FxHashMap, FxHashSet};
use smol_str::SmolStr;
use vlie_common::{Diagnostic, DiagnosticKind, SyntaxKind};
use vlie_def::{ClassItem, ClassKind, Item, ItemLoc, ItemTree, MemberItem, Modifiers, Visibility};
use vlie_hir::{DefKind, Expr, ExprId, FunctionLoc, HirNode, Pat, Stmt};
use vlie_parser::ast::java::Block;
use vlie_parser::{AstNode, SyntaxNode};
use vlie_salsa::{Db, DeclOrigin, FileId, TypeId, WellKnownType};
use vlie_types::{Nullability, Type, TypeKind};

use crate::semantic::{SemanticCheck, SemanticContext, SemanticVisitor};

/// The message of each related location, one per followed call.
const VIA_INVOCATION: &str = "The possible 'this' escape continues here, through this call.";

pub struct ThisEscapeCheck;

impl SemanticCheck for ThisEscapeCheck {
    fn name(&self) -> &'static str {
        "ThisEscapeCheck"
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::PossibleThisEscape]
    }

    fn visitor(&self) -> Box<dyn SemanticVisitor> {
        Box::new(ThisEscapeVisitor)
    }
}

/// The rule reads whole bodies and their inference, so the work happens in
/// `finish`, once per file.
struct ThisEscapeVisitor;

impl SemanticVisitor for ThisEscapeVisitor {
    fn interested_kinds(&self) -> &'static [SyntaxKind] {
        &[SyntaxKind::CONSTRUCTOR_DECL]
    }

    fn visit(&mut self, _node: &SyntaxNode, _cx: &SemanticContext<'_>, _out: &mut Vec<Diagnostic>) {
    }

    fn finish(&mut self, cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
        let kind = DiagnosticKind::PossibleThisEscape;
        if !cx.check_enabled(kind) {
            return;
        }
        vlie_common::counters::record_check(kind);
        let db = cx.db();
        let file = cx.file();
        if !package_exported(db, file) {
            return;
        }
        let tree = vlie_def::queries::item_tree(db, file);
        let root = cx.cst_root();
        let suppressions = crate::suppression::suppressions(db, file);
        for (top, item) in tree.items.iter().enumerate() {
            let Item::Class(class) = item else {
                continue;
            };
            let Some(top_name) = class.name.as_ref() else {
                continue;
            };
            let mut scope = Scope {
                db,
                file_id: file.file_id(db),
                tree,
                root: &root,
                top_name: SmolStr::new(top_name.as_str()),
                memo: FxHashMap::default(),
                active: FxHashSet::default(),
                supertypes: FxHashMap::default(),
            };
            let mut reported: FxHashSet<Arc<[rowan::TextRange]>> = FxHashSet::default();
            let public = class.visibility == Visibility::Public;
            each_class(
                class,
                &ItemLoc::top_level(top as u32),
                public,
                &mut |class, loc| {
                    for chain in scope.class_escapes(class, loc, &suppressions) {
                        if reported.insert(chain.clone()) {
                            out.push(report(scope.file_id, &chain));
                        }
                    }
                },
            );
        }
    }
}

/// The warning at the chain's first point, with a related location for each
/// later one.
fn report(file_id: FileId, chain: &[rowan::TextRange]) -> Diagnostic {
    let mut diagnostic = Diagnostic::new(DiagnosticKind::PossibleThisEscape, chain[0]);
    for range in &chain[1..] {
        diagnostic = diagnostic.with_related(file_id, *range, VIA_INVOCATION);
    }
    diagnostic
}

/// Call `f` on `class` and every member class inside it, at any depth, with
/// whether each one and every class enclosing it are public, a member of an
/// interface or an annotation interface counting as public.
fn each_class(
    class: &ClassItem,
    loc: &ItemLoc,
    public_chain: bool,
    f: &mut impl FnMut(&ClassItem, &ItemLoc),
) {
    if public_chain {
        f(class, loc);
    }
    for (index, member) in class.members.iter().enumerate() {
        if let MemberItem::Nested(inner) = member {
            let public = inner.visibility == Visibility::Public
                || (class.kind.members_are_implicitly_public()
                    && inner.visibility == Visibility::PackagePrivate);
            each_class(
                inner,
                &loc.clone().nested(index as u32),
                public_chain && public,
                f,
            );
        }
    }
}

/// Whether the file's package can be seen by a subclass in another module:
/// any package of the unnamed module, and a package the descriptor of the
/// file's own source root exports, to every module or only to some.
fn package_exported(db: &dyn Db, file: vlie_salsa::SourceFile) -> bool {
    let graph = crate::module_graph::module_graph(db);
    let Some((_, descriptor)) = graph.owning_descriptor(db, file) else {
        return true;
    };
    let tree = vlie_def::queries::item_tree(db, file);
    let package = tree
        .package
        .as_ref()
        .map(|p| {
            p.segments()
                .iter()
                .map(|s| s.as_str())
                .collect::<Vec<_>>()
                .join(".")
        })
        .unwrap_or_default();
    descriptor.exports.iter().any(|e| e.package == package)
}

/// Whether a class whose enclosing classes are all public can be extended
/// from another compilation unit: a class or an interface that is neither
/// final nor sealed.
fn extensible(class: &ClassItem) -> bool {
    matches!(class.kind, ClassKind::Class | ClassKind::Interface)
        && !class.modifiers.contains(Modifiers::FINAL)
        && !class.modifiers.contains(Modifiers::SEALED)
}

/// What a followed body knows about the object under construction: whether
/// its own `this` is that object, and which of its parameters hold it.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
struct Tracking {
    this: bool,
    params: u64,
}

/// One followed body: its lowering and inference, what holds the object in
/// it, and the class that declares it.
struct Frame<'f, 'db> {
    bwsm: &'f vlie_hir::BodyWithSourceMap<'db>,
    inference: &'f vlie_hir::InferenceResult<'db>,
    holders: &'f Holders<'f, 'db>,
    tracking: Tracking,
    class: TypeId<'db>,
}

/// One top-level class's analysis, with the chains of the bodies it has
/// already followed.
struct Scope<'a, 'db> {
    db: &'db dyn Db,
    file_id: FileId,
    tree: &'a ItemTree,
    root: &'a SyntaxNode,
    top_name: SmolStr,
    memo: FxHashMap<(FunctionLoc<'db>, Tracking), Option<Arc<[rowan::TextRange]>>>,
    active: FxHashSet<(FunctionLoc<'db>, Tracking)>,
    supertypes: FxHashMap<TypeId<'db>, FxHashSet<TypeId<'db>>>,
}

impl<'a, 'db> Scope<'a, 'db> {
    /// The escape chain of each unit of `class`: each public or protected
    /// constructor no suppression covers, and each instance field initializer
    /// when one of those constructors runs them.
    fn class_escapes(
        &mut self,
        class: &ClassItem,
        loc: &ItemLoc,
        suppressions: &[crate::suppression::Suppression],
    ) -> Vec<Arc<[rowan::TextRange]>> {
        if class.kind != ClassKind::Class || !extensible(class) {
            return Vec::new();
        }
        let Some(class_id) = self.type_id(loc) else {
            return Vec::new();
        };
        let mut chains = Vec::new();
        let constructors: Vec<u32> = class
            .members
            .iter()
            .enumerate()
            .filter(|(_, m)| matches!(m, MemberItem::Constructor(_)))
            .map(|(i, _)| i as u32)
            .collect();
        // A class that declares no constructor has a public default one, which
        // runs the initializers.
        let mut runs_initializers = constructors.is_empty();
        for index in constructors {
            let MemberItem::Constructor(ctor) = &class.members[index as usize] else {
                continue;
            };
            if !matches!(ctor.visibility, Visibility::Public | Visibility::Protected) {
                continue;
            }
            let func = FunctionLoc::of_member(self.db, self.file_id, loc.clone(), index);
            if self.suppressed(func, suppressions) {
                continue;
            }
            runs_initializers |= self.runs_initializers(class, loc, func);
            let tracking = Tracking {
                this: true,
                params: 0,
            };
            if let Some(chain) = self.escape(func, tracking, class_id) {
                chains.push(chain);
            }
        }
        if runs_initializers {
            for (index, member) in class.members.iter().enumerate() {
                let MemberItem::Field(field) = member else {
                    continue;
                };
                if field.modifiers.contains(Modifiers::STATIC) {
                    continue;
                }
                let func = FunctionLoc::of_member(self.db, self.file_id, loc.clone(), index as u32);
                let tracking = Tracking {
                    this: true,
                    params: 0,
                };
                if let Some(chain) = self.escape(func, tracking, class_id) {
                    chains.push(chain);
                }
            }
        }
        chains
    }

    /// The source type the class at `loc` of this file declares.
    fn type_id(&self, loc: &ItemLoc) -> Option<TypeId<'db>> {
        let fqn = vlie_def::compute_fqn(self.file_id, self.tree, loc);
        (!fqn.class_path.is_empty())
            .then(|| TypeId::new(self.db, DeclOrigin::Source(self.file_id), fqn))
    }

    /// Whether a `this-escape` suppression covers the constructor `func`.
    fn suppressed(
        &self,
        func: FunctionLoc<'db>,
        suppressions: &[crate::suppression::Suppression],
    ) -> bool {
        let bwsm = vlie_hir::function_body(self.db, func);
        let Some(start) = bwsm
            .body
            .body_expr
            .and_then(|e| bwsm.source_map.expr_map_back.get(e).cloned().flatten())
            .map(|ptr| ptr.range.start())
        else {
            return false;
        };
        let kind = DiagnosticKind::PossibleThisEscape;
        suppressions
            .iter()
            .any(|s| s.scope.contains_inclusive(start) && s.silences(kind, kind.default_severity()))
    }

    /// Whether the constructor `func` of `class` runs the instance
    /// initializers: it doesn't invoke `this(...)`, or the chain of
    /// `this(...)` invocations it starts through private and package-private
    /// constructors ends at one that doesn't. A `this(...)` into a public or
    /// protected constructor leaves the initializers to that one.
    fn runs_initializers(&self, class: &ClassItem, loc: &ItemLoc, func: FunctionLoc<'db>) -> bool {
        let mut seen = FxHashSet::default();
        let mut current = func;
        while seen.insert(current) {
            let Some(target) = self.this_call_target(current) else {
                return true;
            };
            let Some(MemberItem::Constructor(ctor)) = class.members.get(target as usize) else {
                return false;
            };
            if matches!(ctor.visibility, Visibility::Public | Visibility::Protected) {
                return false;
            }
            current = FunctionLoc::of_member(self.db, self.file_id, loc.clone(), target);
        }
        false
    }

    /// The member index of the constructor that a body's explicit
    /// `this(...)` invocation calls in the same class, wherever a prologue
    /// of statements puts the invocation (JLS 8.8.7).
    fn this_call_target(&self, func: FunctionLoc<'db>) -> Option<u32> {
        let bwsm = vlie_hir::function_body(self.db, func);
        let block = bwsm
            .source_map
            .expr_map_back
            .get(bwsm.body.body_expr?)?
            .as_ref()?
            .to_node(self.root)?;
        let call = Block::cast(block)?
            .explicit_constructor_invocation()?
            .constructor_invocation()?;
        if call.constructor_invocation_keyword()?.kind() != SyntaxKind::THIS_KW {
            return None;
        }
        let ptr = vlie_hir::CstPtr::new(call.syntax().text_range(), SyntaxKind::CALL_EXPR);
        let call = *bwsm.source_map.expr_map.get(&ptr)?;
        let inference = vlie_infer::inference(self.db, func);
        match inference.constructor_resolution(call)?.kind {
            DefKind::Constructor(member) => Some(member.index),
            _ => None,
        }
    }

    /// The escape chain of `func` under `tracking`, whose own class is
    /// `class`: the positions from the call in `func` down to the leak whose
    /// last position comes first in the source. A body already being followed
    /// contributes nothing again, so recursion ends.
    fn escape(
        &mut self,
        func: FunctionLoc<'db>,
        tracking: Tracking,
        class: TypeId<'db>,
    ) -> Option<Arc<[rowan::TextRange]>> {
        let key = (func, tracking);
        if let Some(chain) = self.memo.get(&key) {
            return chain.clone();
        }
        if !self.active.insert(key) {
            return None;
        }
        let chain = self.compute_escape(func, tracking, class);
        self.active.remove(&key);
        self.memo.insert(key, chain.clone());
        chain
    }

    fn compute_escape(
        &mut self,
        func: FunctionLoc<'db>,
        tracking: Tracking,
        class: TypeId<'db>,
    ) -> Option<Arc<[rowan::TextRange]>> {
        let db = self.db;
        let bwsm = vlie_hir::function_body(db, func);
        let inference = vlie_infer::inference(db, func);
        let body = &bwsm.body;
        let root_expr = body.body_expr?;
        let holders = Holders::new(func, &bwsm, &inference, tracking);
        let frame = Frame {
            bwsm: &bwsm,
            inference: &inference,
            holders: &holders,
            tracking,
            class,
        };
        self.scan(&frame, root_expr)
    }

    /// The escape chain of the expression `start` of a frame's body.
    fn scan(
        &mut self,
        frame: &Frame<'_, 'db>,
        start: ExprId<'db>,
    ) -> Option<Arc<[rowan::TextRange]>> {
        let db = self.db;
        let (bwsm, inference, holders) = (frame.bwsm, frame.inference, frame.holders);
        let (tracking, class) = (frame.tracking, frame.class);
        let body = &bwsm.body;

        // The body in source order, leaving out what a lambda's body does:
        // creating a lambda runs none of it.
        let mut calls = Vec::new();
        let mut stack = vec![HirNode::Expr(start)];
        while let Some(node) = stack.pop() {
            if let HirNode::Expr(id) = node {
                if matches!(body.exprs[id], Expr::Lambda { .. }) {
                    continue;
                }
                if matches!(body.exprs[id], Expr::Call { .. } | Expr::New { .. }) {
                    calls.push(id);
                }
            }
            let mut children = Vec::new();
            vlie_hir::each_child(body, node, |c| children.push(c));
            stack.extend(children.into_iter().rev());
        }

        let mut best: Option<Arc<[rowan::TextRange]>> = None;
        let mut offer = |chain: Arc<[rowan::TextRange]>| {
            let last = |c: &[rowan::TextRange]| c.last().map(|r| r.start());
            if best.as_ref().is_none_or(|b| last(&chain) < last(b)) {
                best = Some(chain);
            }
        };
        for id in calls {
            match &body.exprs[id] {
                Expr::Call {
                    receiver,
                    method_name,
                    args,
                    ..
                } => {
                    let held = holders.held_args(args);
                    if receiver.is_none() && method_name == "this" {
                        let Some(DefKind::Constructor(member)) =
                            inference.constructor_resolution(id).map(|d| &d.kind)
                        else {
                            continue;
                        };
                        let Some(callee) = self.in_scope_function(member.owner, member.index)
                        else {
                            continue;
                        };
                        let Some(MemberItem::Constructor(ctor)) = self.member_item(callee) else {
                            continue;
                        };
                        if matches!(ctor.visibility, Visibility::Public | Visibility::Protected) {
                            continue;
                        }
                        let tracking = Tracking {
                            this: tracking.this,
                            params: mask(&held),
                        };
                        if let Some(at) = self.paren(bwsm, id)
                            && let Some(rest) = self.escape(callee, tracking, member.owner)
                        {
                            offer(prepend(at, &rest));
                        }
                        continue;
                    }
                    if receiver.is_none() && method_name == "super" {
                        continue;
                    }
                    let Some(DefKind::Function(member)) =
                        inference.call_resolutions.get(id).map(|d| &d.kind)
                    else {
                        continue;
                    };
                    let (owner, index) = (member.owner, member.index);
                    if !matches!(
                        owner.origin(db),
                        DeclOrigin::Source(_) | DeclOrigin::Bytecode
                    ) {
                        continue;
                    }
                    let Some(decl) =
                        vlie_def::type_decl_from(db, self.file_id, owner).member(db, index)
                    else {
                        continue;
                    };
                    let is_static = decl.modifiers.contains(Modifiers::STATIC);
                    let on_object = !is_static
                        && match receiver {
                            None => tracking.this && self.is_self_or_supertype(class, owner),
                            Some(r) => {
                                holders.holds(*r)
                                    || (tracking.this
                                        && matches!(
                                            body.exprs[*r],
                                            Expr::Super { qualifier: None }
                                        ))
                            }
                        };
                    let in_scope = self.in_scope(owner);
                    let overridable = in_scope && !is_static && self.overridable(owner, index);
                    if on_object {
                        let Some(at) = self.paren(bwsm, id) else {
                            continue;
                        };
                        if !in_scope {
                            if !object_final_method(db, owner, &decl.modifiers) {
                                offer(Arc::from([at]));
                            }
                        } else if overridable {
                            offer(Arc::from([at]));
                        } else if let Some(callee) = self.in_scope_function(owner, index) {
                            let tracking = Tracking {
                                this: true,
                                params: mask(&held),
                            };
                            if let Some(rest) = self.escape(callee, tracking, owner) {
                                offer(prepend(at, &rest));
                            }
                        }
                        continue;
                    }
                    if !in_scope || overridable {
                        for at in self.leaking_args(frame, args, &held) {
                            offer(Arc::from([at]));
                        }
                    } else if held.iter().any(|h| *h)
                        && let Some(callee) = self.in_scope_function(owner, index)
                        && let Some(at) = self.paren(bwsm, id)
                    {
                        let tracking = Tracking {
                            this: false,
                            params: mask(&held),
                        };
                        if let Some(rest) = self.escape(callee, tracking, owner) {
                            offer(prepend(at, &rest));
                        }
                    }
                }
                Expr::New { args, .. } => {
                    let held = holders.held_args(args);
                    let Some(TypeKind::Applied { base, .. }) =
                        inference.expr_types.get(id).map(|t| t.kind(db).clone())
                    else {
                        continue;
                    };
                    if !matches!(
                        base.origin(db),
                        DeclOrigin::Source(_) | DeclOrigin::Bytecode
                    ) || self.in_scope(base)
                    {
                        continue;
                    }
                    for at in self.leaking_args(frame, args, &held) {
                        offer(Arc::from([at]));
                    }
                }
                _ => {}
            }
        }
        best
    }

    /// The positions of the arguments of a call to code outside the scope
    /// that hand it the object: one that holds it, and a lambda or a method
    /// reference whose invocation would leak it.
    fn leaking_args(
        &mut self,
        frame: &Frame<'_, 'db>,
        args: &[ExprId<'db>],
        held: &[bool],
    ) -> Vec<rowan::TextRange> {
        let mut out = Vec::new();
        for (arg, held) in args.iter().zip(held) {
            if (*held || self.invocation_leaks(frame, *arg))
                && let Some(at) = self.argument(frame.bwsm, *arg)
            {
                out.push(at);
            }
        }
        out
    }

    /// Whether `arg`, a lambda or a method reference bound to the object,
    /// possibly cast, would leak the object when invoked.
    fn invocation_leaks(&mut self, frame: &Frame<'_, 'db>, arg: ExprId<'db>) -> bool {
        let db = self.db;
        let body = &frame.bwsm.body;
        let mut arg = arg;
        while let Expr::Cast { expr, .. } = &body.exprs[arg] {
            arg = *expr;
        }
        match &body.exprs[arg] {
            Expr::Lambda { body: lambda, .. } => self.scan(frame, *lambda).is_some(),
            Expr::MethodRef {
                receiver: Some(receiver),
                ..
            } if frame.holders.holds(*receiver) => {
                let Some(DefKind::Function(member)) =
                    frame.inference.method_ref_resolution(arg).map(|d| &d.kind)
                else {
                    return false;
                };
                let (owner, index) = (member.owner, member.index);
                let Some(decl) =
                    vlie_def::type_decl_from(db, self.file_id, owner).member(db, index)
                else {
                    return false;
                };
                if decl.modifiers.contains(Modifiers::STATIC) {
                    return false;
                }
                if !self.in_scope(owner) {
                    return !object_final_method(db, owner, &decl.modifiers);
                }
                if self.overridable(owner, index) {
                    return true;
                }
                let tracking = Tracking {
                    this: true,
                    params: 0,
                };
                self.in_scope_function(owner, index)
                    .is_some_and(|callee| self.escape(callee, tracking, owner).is_some())
            }
            _ => false,
        }
    }

    /// Whether `owner` is declared inside this top-level class.
    fn in_scope(&self, owner: TypeId<'db>) -> bool {
        matches!(owner.origin(self.db), DeclOrigin::Source(file)
            if vlie_salsa::same_declaring_file(self.db, file, self.file_id))
            && owner.fqn(self.db).class_path.first() == Some(&self.top_name)
    }

    /// The item-tree location of `owner`, a type inside this top-level class.
    fn class_loc(&self, owner: TypeId<'db>) -> Option<ItemLoc> {
        if !self.in_scope(owner) {
            return None;
        }
        vlie_def::locate_class_path(self.tree, &owner.fqn(self.db).class_path)
    }

    /// The body of the member `index` of `owner`, a type inside this
    /// top-level class.
    fn in_scope_function(&self, owner: TypeId<'db>, index: u32) -> Option<FunctionLoc<'db>> {
        let loc = self.class_loc(owner)?;
        Some(FunctionLoc::of_member(self.db, self.file_id, loc, index))
    }

    /// The member item a body of this file is the body of.
    fn member_item(&self, func: FunctionLoc<'db>) -> Option<&'a MemberItem> {
        let class = class_at(self.tree, func.item_loc(self.db)?)?;
        class.members.get(func.member(self.db)? as usize)
    }

    /// Whether the method `index` of `owner`, a type inside this top-level
    /// class, can be overridden from another compilation unit: it isn't
    /// private, static or final, and `owner` and every class enclosing it are
    /// public and `owner` can be extended.
    fn overridable(&self, owner: TypeId<'db>, index: u32) -> bool {
        let Some(loc) = self.class_loc(owner) else {
            return false;
        };
        let Some(MemberItem::Method(method)) =
            class_at(self.tree, &loc).and_then(|c| c.members.get(index as usize))
        else {
            return false;
        };
        if method.visibility == Visibility::Private
            || method.modifiers.contains(Modifiers::STATIC)
            || method.modifiers.contains(Modifiers::FINAL)
        {
            return false;
        }
        let mut open = false;
        let top = ItemLoc::top_level(loc.top_level);
        each_class_at(self.tree, &top, &mut |class, at| {
            if *at == loc {
                open = extensible(class);
            }
        });
        open
    }

    /// Whether `owner` is `class` or one of its supertypes, so an unqualified
    /// call of its method in `class` has `this` as its receiver, not an
    /// enclosing instance.
    fn is_self_or_supertype(&mut self, class: TypeId<'db>, owner: TypeId<'db>) -> bool {
        if class == owner {
            return true;
        }
        let db = self.db;
        self.supertypes
            .entry(class)
            .or_insert_with(|| {
                let ty = Type::new(
                    db,
                    TypeKind::Applied {
                        base: class,
                        args: Box::new([]),
                        outer: None,
                    },
                    Nullability::NotNull,
                );
                vlie_infer::parameterized_supertypes(
                    db,
                    vlie_def::ClassViewKey::of_file(db, self.file_id),
                    ty,
                )
                .iter()
                .filter_map(|t| match t.kind(db) {
                    TypeKind::Applied { base, .. } => Some(*base),
                    _ => None,
                })
                .collect()
            })
            .contains(&owner)
    }

    /// javac's position of a call: the `(` of its argument list.
    fn paren(
        &self,
        bwsm: &vlie_hir::BodyWithSourceMap<'db>,
        id: ExprId<'db>,
    ) -> Option<rowan::TextRange> {
        let ptr = bwsm.source_map.expr_map_back.get(id)?.as_ref()?;
        let call = ptr.to_node(self.root)?;
        let args = call.children().find(|c| c.kind() == SyntaxKind::ARG_LIST)?;
        args.children_with_tokens()
            .filter_map(|e| e.into_token())
            .find(|t| t.kind() == SyntaxKind::L_PAREN)
            .map(|t| t.text_range())
    }

    /// javac's position of a passed argument: the `?` of a conditional, and
    /// the argument itself otherwise.
    fn argument(
        &self,
        bwsm: &vlie_hir::BodyWithSourceMap<'db>,
        id: ExprId<'db>,
    ) -> Option<rowan::TextRange> {
        let ptr = bwsm.source_map.expr_map_back.get(id)?.as_ref()?;
        if ptr.kind == SyntaxKind::TERNARY_EXPR {
            let node = ptr.to_node(self.root)?;
            return node
                .children_with_tokens()
                .filter_map(|e| e.into_token())
                .find(|t| t.kind() == SyntaxKind::QUESTION)
                .map(|t| t.text_range());
        }
        Some(ptr.range)
    }
}

/// The class at `loc` in `tree`.
fn class_at<'t>(tree: &'t ItemTree, loc: &ItemLoc) -> Option<&'t ClassItem> {
    let Some(Item::Class(top)) = tree.items.get(loc.top_level as usize) else {
        return None;
    };
    let mut class = top;
    for &index in loc.nesting.iter() {
        let Some(MemberItem::Nested(inner)) = class.members.get(index as usize) else {
            return None;
        };
        class = inner;
    }
    Some(class)
}

/// [`each_class`] from the top-level class at `top`.
fn each_class_at(tree: &ItemTree, top: &ItemLoc, f: &mut impl FnMut(&ClassItem, &ItemLoc)) {
    if let Some(class) = class_at(tree, top) {
        each_class(class, top, class.visibility == Visibility::Public, f);
    }
}

/// Whether a method of `owner` with `modifiers` is a final method of
/// `java.lang.Object`, which no subclass can override and which hands the
/// object to nothing.
fn object_final_method(db: &dyn Db, owner: TypeId<'_>, modifiers: &Modifiers) -> bool {
    owner.is(db, WellKnownType::JavaLangObject) && modifiers.contains(Modifiers::FINAL)
}

/// `at` followed by `rest`.
fn prepend(at: rowan::TextRange, rest: &[rowan::TextRange]) -> Arc<[rowan::TextRange]> {
    std::iter::once(at).chain(rest.iter().copied()).collect()
}

/// The parameter mask of the arguments that hold the object, the first 64.
fn mask(held: &[bool]) -> u64 {
    held.iter()
        .take(64)
        .enumerate()
        .filter(|(_, h)| **h)
        .fold(0, |m, (i, _)| m | (1 << i))
}

/// Which expressions of one body hold the object under construction: its
/// `this` when the body's `this` is that object, a read of a local that
/// holds it where the read runs, and a cast or a conditional of one.
struct Holders<'b, 'db> {
    func: FunctionLoc<'db>,
    bwsm: &'b vlie_hir::BodyWithSourceMap<'db>,
    inference: &'b vlie_hir::InferenceResult<'db>,
    this: bool,
    /// The locals that hold the object at the point the walk has reached.
    bindings: FxHashSet<vlie_hir::BindingId<'db>>,
    /// The reads of a local that run while the local holds the object.
    reads: FxHashSet<ExprId<'db>>,
}

/// One step of the walk [`Holders::new`] makes over a body.
enum Step<'db> {
    Enter(HirNode<'db>),
    Exit(HirNode<'db>),
    /// The end of one pass over a loop, which began when the walk knew
    /// `bindings` holders.
    LoopEnd {
        id: ExprId<'db>,
        bindings: usize,
    },
}

impl<'b, 'db> Holders<'b, 'db> {
    /// Walk the body in evaluation order, taking the branches of an `if` and
    /// the cases of a `switch` one after another as javac does: a parameter
    /// a followed call passes the object holds it from the start, and a local
    /// holds it from the point an assignment or an initializer of a holder
    /// runs, never losing it to a later assignment. A loop, and a basic
    /// `for` statement with its init, is walked again until a pass adds no
    /// holder, since a later pass reads what an earlier one assigned.
    fn new(
        func: FunctionLoc<'db>,
        bwsm: &'b vlie_hir::BodyWithSourceMap<'db>,
        inference: &'b vlie_hir::InferenceResult<'db>,
        tracking: Tracking,
    ) -> Self {
        let body = &bwsm.body;
        let mut holders = Holders {
            func,
            bwsm,
            inference,
            this: tracking.this,
            bindings: FxHashSet::default(),
            reads: FxHashSet::default(),
        };
        for (i, pat) in body.params.iter().enumerate().take(64) {
            if tracking.params & (1 << i) != 0
                && let Pat::Bind { binding, .. } = body.pats[*pat]
            {
                holders.bindings.insert(binding);
            }
        }
        let Some(root) = body.body_expr else {
            return holders;
        };
        let mut stack = vec![Step::Enter(HirNode::Expr(root))];
        while let Some(step) = stack.pop() {
            match step {
                Step::Enter(node) => {
                    if let HirNode::Expr(id) = node
                        && holders.repeats(id)
                    {
                        stack.push(Step::LoopEnd {
                            id,
                            bindings: holders.bindings.len(),
                        });
                    }
                    stack.push(Step::Exit(node));
                    let mut children = Vec::new();
                    vlie_hir::each_child(body, node, |c| children.push(c));
                    stack.extend(children.into_iter().rev().map(Step::Enter));
                }
                Step::Exit(node) => holders.exit(node),
                Step::LoopEnd { id, bindings } => {
                    if holders.bindings.len() > bindings {
                        stack.push(Step::Enter(HirNode::Expr(id)));
                    }
                }
            }
        }
        holders
    }

    /// Whether the walk repeats `id` until a pass adds no holder: a loop, or
    /// for a basic `for` statement the block holding its init and its loop,
    /// since javac repeats the whole statement and a later pass's init reads
    /// what the body assigned.
    fn repeats(&self, id: ExprId<'db>) -> bool {
        let is_for = || {
            self.bwsm
                .source_map
                .expr_map_back
                .get(id)
                .and_then(|p| p.as_ref())
                .is_some_and(|p| p.kind == SyntaxKind::FOR_STMT)
        };
        match self.bwsm.body.exprs[id] {
            Expr::Loop { .. } => !is_for(),
            Expr::Block { .. } => is_for(),
            _ => false,
        }
    }

    /// Record what `node` does once its children have run: a read of a
    /// holder, or an assignment or initializer that makes a local one.
    fn exit(&mut self, node: HirNode<'db>) {
        let body = &self.bwsm.body;
        match node {
            HirNode::Stmt(stmt) => {
                if let Stmt::Let {
                    pat,
                    initializer: Some(init),
                    ..
                } = &body.stmts[stmt]
                    && let Pat::Bind { binding, .. } = body.pats[*pat]
                    && self.holds(*init)
                {
                    self.bindings.insert(binding);
                }
            }
            HirNode::Expr(id) => match &body.exprs[id] {
                Expr::Assign { target, value } => {
                    if let Some(binding) = self.local(*target)
                        && self.holds(*value)
                    {
                        self.bindings.insert(binding);
                    }
                }
                Expr::LocalRef(_) | Expr::Path(_)
                    if self.local(id).is_some_and(|b| self.bindings.contains(&b)) =>
                {
                    self.reads.insert(id);
                }
                _ => {}
            },
        }
    }

    /// The local of this body that `id` names.
    fn local(&self, id: ExprId<'db>) -> Option<vlie_hir::BindingId<'db>> {
        match &self.bwsm.body.exprs[id] {
            Expr::LocalRef(binding) => Some(*binding),
            Expr::Path(_) => match self.inference.path_resolutions.get(id)?.kind {
                DefKind::Local {
                    body_owner,
                    binding,
                } if body_owner == self.func => Some(binding),
                _ => None,
            },
            _ => None,
        }
    }

    /// Whether the value of `id` is the object under construction.
    fn holds(&self, id: ExprId<'db>) -> bool {
        let body = &self.bwsm.body;
        match &body.exprs[id] {
            Expr::This { qualifier: None } => self.this,
            Expr::Cast { expr, .. } => self.holds(*expr),
            Expr::If {
                then_branch,
                else_branch: Some(else_branch),
                ..
            } if self
                .bwsm
                .source_map
                .expr_map_back
                .get(id)
                .and_then(|p| p.as_ref())
                .is_some_and(|p| p.kind == SyntaxKind::TERNARY_EXPR) =>
            {
                self.holds(*then_branch) || self.holds(*else_branch)
            }
            _ => self.reads.contains(&id),
        }
    }

    /// Which of `args` hold the object.
    fn held_args(&self, args: &[ExprId<'db>]) -> Vec<bool> {
        args.iter().map(|a| self.holds(*a)).collect()
    }
}
