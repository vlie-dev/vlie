// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! J05016: the field an inner class gets for its enclosing instance clashes
//! with a field a superclass declares (`Lower.checkConflicts`).
//!
//! javac's `Lower` gives every inner class, a member class that isn't
//! static or a local or anonymous class in an instance context, a synthetic
//! field `this$N` for its enclosing instance (`Lower.makeOuterThisVarSymbol`).
//! `N` counts the enclosing instances of the class around it, and a `$` is
//! appended while the class itself declares a member of that name
//! (`Lower.outerThisName`). From release 18 javac keeps the field only when a
//! body of the class outside its constructors reads the enclosing instance,
//! or the class is serializable (`Lower.shouldEmitOuterThis`); a constructor
//! reads it from its own parameter. `Lower.checkConflicts` then reports a
//! kept field whose name and erasure a field a superclass declares shares, at
//! the class, a superclass from source or from a class file alike.
//!
//! What this check reads as a use of the enclosing instance is what it can
//! tell for certain: `Outer.this` naming another class, and a bare name or an
//! unqualified call that resolves to an instance member of a class the inner
//! class doesn't inherit. A use it can't see, such as one only a class nested
//! in the inner class makes, leaves a field it reads as not kept, so the
//! check never reports a field javac drops.

use rustc_hash::FxHashSet;
use smol_str::SmolStr;
use vlie_common::{Diagnostic, DiagnosticKind, JavaVersion, SyntaxKind};
use vlie_hir::{DefKind, Expr, FunctionLoc, InnerClass};
use vlie_parser::SyntaxNode;
use vlie_salsa::{DeclOrigin, TypeId, WellKnownType};

use crate::semantic::common::{class_item_of, qualified_class_ref, resolve_in_owner};
use crate::semantic::{SemanticCheck, SemanticContext, SemanticVisitor};

/// J05016 for an inner class's kept enclosing-instance field that a field of
/// a superclass clashes with.
pub struct SyntheticNameConflictCheck;

impl SemanticCheck for SyntheticNameConflictCheck {
    fn name(&self) -> &'static str {
        "SyntheticNameConflictCheck"
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::SyntheticNameConflict]
    }

    fn visitor(&self) -> Box<dyn SemanticVisitor> {
        Box::new(SyntheticNameVisitor)
    }
}

/// The rule reads the inferred bodies of each class, so the work happens in
/// `finish`, which the driver calls once per file.
struct SyntheticNameVisitor;

impl SemanticVisitor for SyntheticNameVisitor {
    fn interested_kinds(&self) -> &'static [SyntaxKind] {
        &[SyntaxKind::CLASS_DECL]
    }

    fn visit(&mut self, _node: &SyntaxNode, _cx: &SemanticContext<'_>, _out: &mut Vec<Diagnostic>) {
    }

    fn finish(&mut self, cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
        let db = cx.db();
        let file = cx.file();
        let versions = vlie_salsa::resolve_target_versions(db, file.file_id(db));
        let optimized = versions.java >= JavaVersion(18);
        let bodies: Vec<FunctionLoc<'_>> = cx
            .functions()
            .into_iter()
            .chain(vlie_hir::file_field_initializers(db, file))
            .collect();
        let root = cx.cst_root();

        // Member classes, which the item tree declares.
        for node in root
            .descendants()
            .filter(|n| n.kind() == SyntaxKind::CLASS_DECL)
        {
            let Some(class) =
                qualified_class_ref(&node).and_then(|r| cx.resolve_type_ref_at(&node, &r))
            else {
                continue;
            };
            if !matches!(class.origin(db), DeclOrigin::Source(_)) {
                continue;
            }
            let Some(enclosing) = vlie_def::enclosing_instance_class(db, class) else {
                continue;
            };
            let Some(at) = vlie_parser::positioning::declaration_keyword(&node) else {
                continue;
            };
            let own: Vec<FunctionLoc<'_>> = bodies
                .iter()
                .copied()
                .filter(|f| f.inner(db).is_empty() && owner_of(cx, *f) == Some(class))
                .filter(|f| !is_member_constructor(cx, *f))
                .collect();
            let candidate = Candidate {
                class,
                enclosing,
                at: at.text_range(),
                bodies: own,
            };
            candidate.check(cx, optimized, out);
        }

        // Local and anonymous classes declared in an instance member's body.
        for &declaring in bodies.iter().filter(|f| f.inner(db).is_empty()) {
            let Some(owner) = owner_of(cx, declaring) else {
                continue;
            };
            if is_static_member(cx, declaring) {
                continue;
            }
            let body = vlie_hir::function_body(db, declaring);
            for (index, info) in body.body.local_classes.iter().enumerate() {
                let index = index as u32;
                if info.parent_local_index.is_some()
                    || info.parent_anonymous_index.is_some()
                    || info.declaration_site.kind != SyntaxKind::CLASS_DECL
                {
                    continue;
                }
                let Some(class) = vlie_hir::local_class_type_id(db, &body.body, declaring, index)
                else {
                    continue;
                };
                let Some(at) = info
                    .declaration_site
                    .to_node(&root)
                    .and_then(|n| vlie_parser::positioning::declaration_keyword(&n))
                else {
                    continue;
                };
                let candidate = Candidate {
                    class,
                    enclosing: owner,
                    at: at.text_range(),
                    bodies: inner_bodies(cx, declaring, InnerClass::Local(index)),
                };
                candidate.check(cx, optimized, out);
            }
            for (index, info) in body.body.anonymous_classes.iter().enumerate() {
                let index = index as u32;
                let class = vlie_hir::anonymous_class_type_id(db, declaring, index);
                // javac's tree of an anonymous class stands at its body's `{`.
                let Some(at) = info
                    .declaration_site
                    .as_ref()
                    .and_then(|site| site.to_node(&root))
                    .and_then(|creation| {
                        creation
                            .children()
                            .find(|c| c.kind() == SyntaxKind::CLASS_BODY)
                    })
                    .and_then(|body| {
                        body.children_with_tokens()
                            .filter_map(|e| e.into_token())
                            .find(|t| t.kind() == SyntaxKind::L_BRACE)
                    })
                else {
                    continue;
                };
                let candidate = Candidate {
                    class,
                    enclosing: owner,
                    at: at.text_range(),
                    bodies: inner_bodies(cx, declaring, InnerClass::Anonymous(index)),
                };
                candidate.check(cx, optimized, out);
            }
        }
    }
}

/// An inner class with an enclosing instance, and its bodies outside its
/// constructors.
struct Candidate<'db> {
    class: TypeId<'db>,
    /// The class of its enclosing instance.
    enclosing: TypeId<'db>,
    /// Where javac reports the class.
    at: rowan::TextRange,
    bodies: Vec<FunctionLoc<'db>>,
}

impl<'db> Candidate<'db> {
    fn check(&self, cx: &SemanticContext<'db>, optimized: bool, out: &mut Vec<Diagnostic>) {
        let db = cx.db();
        let name = self.field_name(cx);
        let kept = !optimized || is_serializable(cx, self.class) || self.reads_enclosing(cx);
        if !kept {
            return;
        }
        // The superclasses, nearest first, that declare a field of the name
        // whose type erases to the enclosing class. A class file's synthetic
        // fields aren't read, so each field it declares is a user's, which
        // `checkConflicts` sets against the synthetic one.
        let mut seen = FxHashSet::default();
        let mut current = superclass(cx, self.class);
        while let Some(class) = current {
            if !seen.insert(class) {
                break;
            }
            let clashes = match class.origin(db) {
                DeclOrigin::Source(_) => class_item_of(cx, class).is_some_and(|item| {
                    item.members.iter().any(|member| match member {
                        vlie_def::MemberItem::Field(field) => {
                            field.name.as_str() == name.as_str()
                                && resolve_in_owner(cx, class, &field.type_ref)
                                    == Some(self.enclosing)
                        }
                        _ => false,
                    })
                }),
                _ => {
                    let decl = cx.type_decl(class);
                    decl.members(db).iter().any(|member| {
                        matches!(member.kind, vlie_def::MemberDeclKind::Field { .. })
                            && member.name.as_str() == name.as_str()
                            && decl
                                .member_type_ref(db, member.member_index)
                                .and_then(|t| resolve_in_owner(cx, class, &t))
                                == Some(self.enclosing)
                    })
                }
            };
            if clashes {
                let fqn = class.fqn(db);
                let location = fqn
                    .class_path
                    .iter()
                    .map(|n| n.as_str())
                    .collect::<Vec<_>>()
                    .join(".");
                let location = if fqn.package.is_empty() {
                    location
                } else {
                    format!("{}.{location}", fqn.package)
                };
                out.push(Diagnostic::with_args(
                    DiagnosticKind::SyntheticNameConflict,
                    self.at,
                    [name, SmolStr::new(location)],
                ));
                return;
            }
            current = superclass(cx, class);
        }
    }

    /// `this$N`, `N` the number of enclosing instances its enclosing class
    /// has, with a `$` appended while the class declares a member of that
    /// name (`Lower.outerThisName`).
    fn field_name(&self, cx: &SemanticContext<'db>) -> SmolStr {
        let db = cx.db();
        let mut depth = 0;
        let mut outer = self.enclosing;
        while let Some(next) = vlie_def::enclosing_instance_class(db, outer) {
            depth += 1;
            outer = next;
        }
        let own: FxHashSet<SmolStr> = cx
            .type_decl(self.class)
            .members(db)
            .iter()
            .map(|m| SmolStr::new(m.name.as_str()))
            .collect();
        let mut name = format!("this${depth}");
        while own.contains(name.as_str()) {
            name.push('$');
        }
        SmolStr::new(name)
    }

    /// Whether a body of the class outside its constructors reads its
    /// enclosing instance, which then keeps the field.
    fn reads_enclosing(&self, cx: &SemanticContext<'db>) -> bool {
        let db = cx.db();
        let own = supertype_closure(cx, self.class);
        let own_name = self
            .class
            .fqn(db)
            .class_path
            .last()
            .map(|n| SmolStr::new(n.as_str()));
        self.bodies.iter().any(|&func| {
            let body = vlie_hir::function_body(db, func);
            let inference = vlie_infer::inference(db, func);
            body.body.exprs.iter().any(|(id, expr)| {
                let resolved = match expr {
                    Expr::This {
                        qualifier: Some(qualifier),
                    } => return own_name.as_ref() != Some(qualifier),
                    Expr::Path(_) => inference.path_resolutions.get(id),
                    Expr::Call { receiver: None, .. } => inference.call_resolutions.get(id),
                    _ => None,
                };
                let Some(def) = resolved else {
                    return false;
                };
                let (DefKind::Field(member) | DefKind::Function(member)) = &def.kind else {
                    return false;
                };
                !own.contains(&member.owner)
                    && cx
                        .type_decl(member.owner)
                        .member(db, member.index)
                        .is_some_and(|m| !m.modifiers.contains(vlie_def::Modifiers::STATIC))
            })
        })
    }
}

/// The bodies of the local or anonymous class `class` that `declaring`
/// declares, outside its constructors.
fn inner_bodies<'db>(
    cx: &SemanticContext<'db>,
    declaring: FunctionLoc<'db>,
    class: InnerClass,
) -> Vec<FunctionLoc<'db>> {
    let db = cx.db();
    vlie_hir::inner_class_bodies(db, declaring, class)
        .into_iter()
        .filter(|f| f.parent(db) == declaring)
        .filter(|f| {
            !matches!(
                vlie_hir::inner_member_item(db, *f),
                Some(vlie_def::MemberItem::Constructor(_))
            )
        })
        .collect()
}

/// The class the item tree declares that the member `func` is a body of.
fn owner_of<'db>(cx: &SemanticContext<'db>, func: FunctionLoc<'db>) -> Option<TypeId<'db>> {
    let db = cx.db();
    let file_id = func.file(db);
    let sf = db.lookup_file(file_id)?;
    let tree = vlie_def::queries::item_tree(db, sf);
    let fqn = vlie_def::compute_fqn(file_id, tree, func.item_loc(db)?);
    if fqn.class_path.is_empty() {
        return None;
    }
    Some(TypeId::new(db, DeclOrigin::Source(file_id), fqn))
}

/// The member of its class the body `func` belongs to.
fn member_of<'db>(
    cx: &SemanticContext<'db>,
    func: FunctionLoc<'db>,
) -> Option<vlie_def::MemberItem> {
    let db = cx.db();
    let sf = db.lookup_file(func.file(db))?;
    let tree = vlie_def::queries::item_tree(db, sf);
    func.class_member(db, tree).cloned()
}

fn is_member_constructor(cx: &SemanticContext<'_>, func: FunctionLoc<'_>) -> bool {
    matches!(
        member_of(cx, func),
        Some(vlie_def::MemberItem::Constructor(_))
    )
}

/// Whether the member whose body `func` is is static, a static method,
/// initializer or field, where no enclosing instance exists.
fn is_static_member(cx: &SemanticContext<'_>, func: FunctionLoc<'_>) -> bool {
    match member_of(cx, func) {
        Some(vlie_def::MemberItem::Method(m)) => m.modifiers.contains(vlie_def::Modifiers::STATIC),
        Some(vlie_def::MemberItem::Field(f)) => f.modifiers.contains(vlie_def::Modifiers::STATIC),
        Some(vlie_def::MemberItem::Initializer(i)) => i.is_static,
        Some(vlie_def::MemberItem::Constructor(_)) => false,
        // A body of an unknown kind has no instance this check can rely on.
        _ => true,
    }
}

/// The superclass of `class`, of any origin.
fn superclass<'db>(cx: &SemanticContext<'db>, class: TypeId<'db>) -> Option<TypeId<'db>> {
    let db = cx.db();
    vlie_infer::direct_supertypes(db, cx.view(), class)
        .into_iter()
        .find(|s| cx.type_decl(*s).kind(db).is_class_like())
}

/// `class` and every class and interface it extends or implements.
fn supertype_closure<'db>(cx: &SemanticContext<'db>, class: TypeId<'db>) -> FxHashSet<TypeId<'db>> {
    let db = cx.db();
    let mut seen = FxHashSet::default();
    let mut stack = vec![class];
    while let Some(current) = stack.pop() {
        if seen.insert(current) {
            stack.extend(vlie_infer::direct_supertypes(db, cx.view(), current));
        }
    }
    seen
}

/// Whether `class` is `java.io.Serializable` or a subtype of it
/// (`Resolve.isSerializable`).
fn is_serializable(cx: &SemanticContext<'_>, class: TypeId<'_>) -> bool {
    let db = cx.db();
    supertype_closure(cx, class)
        .iter()
        .any(|t| t.is(db, WellKnownType::JavaIoSerializable))
}
