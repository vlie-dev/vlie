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
//! body of the class or of a nested class reads the enclosing-instance field,
//! or the class is serializable (`Lower.shouldEmitOuterThis`); a constructor
//! reads it from its own parameter. `Lower.checkConflicts` then reports a
//! kept field whose name and erasure a field a superclass declares shares, at
//! the class, a superclass from source or from a class file alike.
//!
//! Like `Lower.makeOuterThis` and `Lower.makeOwnerThis`, this check follows
//! the enclosing-instance chain to the receiver of a qualified `this`, bare
//! member name, or unqualified call. Each traversed field is kept, including
//! fields of classes surrounding a nested body. A constructor uses its own
//! enclosing-instance parameter for the first link and fields for the rest.

use rustc_hash::{FxHashMap, FxHashSet};
use smol_str::SmolStr;
use vlie_common::{Diagnostic, DiagnosticKind, JavaVersion, SyntaxKind};
use vlie_hir::{DefKind, Expr, FunctionLoc, MemberId};
use vlie_salsa::{DeclOrigin, TypeId, WellKnownType};
use vlie_types::TypeKind;

use crate::hir::HirFileCheck;
use crate::semantic::SemanticContext;
use crate::semantic::common::{class_item_of, qualified_class_ref, resolve_in_owner};

/// J05016 for an inner class's kept enclosing-instance field that a field of
/// a superclass clashes with.
pub struct SyntheticNameConflictCheck;

impl HirFileCheck for SyntheticNameConflictCheck {
    fn name(&self) -> &'static str {
        "SyntheticNameConflictCheck"
    }

    fn kinds(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::SyntheticNameConflict]
    }

    fn check<'db>(&self, cx: &SemanticContext<'db>, out: &mut Vec<Diagnostic>) {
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
        let mut candidates = Vec::new();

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
            let Some(enclosing) = vlie_def::enclosing_instance_class_in(db, cx.view(), class)
            else {
                continue;
            };
            let Some(at) = vlie_parser::positioning::declaration_keyword(&node) else {
                continue;
            };
            candidates.push(Candidate {
                class,
                enclosing,
                at: at.text_range(),
            });
        }

        // The HIR body list includes bodies of classes at every depth.
        for &declaring in &bodies {
            let body = vlie_hir::function_body(db, declaring);
            if body.body.local_classes.is_empty() && body.body.anonymous_classes.is_empty() {
                continue;
            }
            let static_context = is_static_member(cx, declaring);
            for (index, info) in body.body.local_classes.iter().enumerate() {
                let index = index as u32;
                let member = info.parent_local_index.is_some()
                    || info.parent_anonymous_index.is_some();
                if (!member && static_context)
                    || info.declaration_site.kind != SyntaxKind::CLASS_DECL
                {
                    continue;
                }
                let Some(class) = vlie_hir::local_class_type_id(db, &body.body, declaring, index)
                else {
                    continue;
                };
                if !vlie_hir::is_inner_body_class(db, class) {
                    continue;
                }
                let Some(enclosing) = vlie_infer::lexically_enclosing_class(db, class) else {
                    continue;
                };
                let Some(at) = info
                    .declaration_site
                    .to_node(&root)
                    .and_then(|n| vlie_parser::positioning::declaration_keyword(&n))
                else {
                    continue;
                };
                candidates.push(Candidate {
                    class,
                    enclosing,
                    at: at.text_range(),
                });
            }
            if static_context {
                continue;
            }
            for (index, info) in body.body.anonymous_classes.iter().enumerate() {
                let index = index as u32;
                let class = vlie_hir::anonymous_class_type_id(db, declaring, index);
                let Some(enclosing) = vlie_infer::lexically_enclosing_class(db, class) else {
                    continue;
                };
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
                candidates.push(Candidate {
                    class,
                    enclosing,
                    at: at.text_range(),
                });
            }
        }
        let enclosing_instances: FxHashMap<_, _> = candidates
            .iter()
            .map(|candidate| (candidate.class, candidate.enclosing))
            .collect();
        if candidates.is_empty() {
            return;
        }
        let reads = if optimized {
            enclosing_reads(cx, &bodies, &enclosing_instances)
        } else {
            FxHashSet::default()
        };
        for candidate in candidates {
            candidate.check(cx, optimized, &enclosing_instances, &reads, out);
        }
    }
}

/// An inner class with an enclosing instance.
struct Candidate<'db> {
    class: TypeId<'db>,
    /// The class of its enclosing instance.
    enclosing: TypeId<'db>,
    /// Where javac reports the class.
    at: rowan::TextRange,
}

impl<'db> Candidate<'db> {
    fn check(
        &self,
        cx: &SemanticContext<'db>,
        optimized: bool,
        enclosing_instances: &FxHashMap<TypeId<'db>, TypeId<'db>>,
        reads: &FxHashSet<TypeId<'db>>,
        out: &mut Vec<Diagnostic>,
    ) {
        let db = cx.db();
        let kept = !optimized || reads.contains(&self.class) || is_serializable(cx, self.class);
        if !kept {
            return;
        }
        let name = self.field_name(cx, enclosing_instances);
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
                DeclOrigin::Local { .. } | DeclOrigin::Anonymous { .. } => {
                    vlie_hir::local_or_anon_members(db, class).is_some_and(|members| {
                        members.iter().any(|member| match member {
                            vlie_def::MemberItem::Field(field) if field.name.as_str() == name.as_str() => {
                                let ty = vlie_infer::resolve_body_class_member_type(
                                    db, cx.view(), &cx.import_map(), class, &field.type_ref,
                                );
                                matches!(ty.kind(db), TypeKind::Applied { base, .. } if *base == self.enclosing)
                            }
                            _ => false,
                        })
                    })
                }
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
    fn field_name(
        &self,
        cx: &SemanticContext<'db>,
        enclosing_instances: &FxHashMap<TypeId<'db>, TypeId<'db>>,
    ) -> SmolStr {
        let db = cx.db();
        let depth = enclosing_chain(self.enclosing, enclosing_instances).len() - 1;
        let mut name = format!("this${depth}");
        let local_members = vlie_hir::local_or_anon_members(db, self.class);
        let decl = cx.type_decl(self.class);
        while if let Some(members) = &local_members {
            members.iter().any(|member| match member {
                vlie_def::MemberItem::Field(field) => field.name.as_str() == name,
                vlie_def::MemberItem::Method(method) => method.name.as_str() == name,
                vlie_def::MemberItem::Nested(class) => class.name.as_ref().is_some_and(|n| n.as_str() == name),
                _ => false,
            })
        } else {
            decl.members(db).iter().any(|member| member.name.as_str() == name)
        } {
            name.push('$');
        }
        SmolStr::new(name)
    }
}

/// The receiver's enclosing-instance chain, including the receiver itself.
fn enclosing_chain<'db>(
    class: TypeId<'db>,
    enclosing_instances: &FxHashMap<TypeId<'db>, TypeId<'db>>,
) -> Vec<TypeId<'db>> {
    let mut chain = Vec::new();
    let mut seen = FxHashSet::default();
    let mut current = Some(class);
    while let Some(class) = current {
        if !seen.insert(class) {
            break;
        }
        chain.push(class);
        current = enclosing_instances.get(&class).copied();
    }
    chain
}

/// Every class whose enclosing-instance field a body uses. javac's
/// `Lower.makeOuterThis` and `makeOwnerThis` mark each link on the way to
/// the exact receiver (JLS 15.8.4, 6.5.6.1 and 15.12.1). The first link
/// in a constructor is its parameter, so only later links keep fields.
fn enclosing_reads<'db>(
    cx: &SemanticContext<'db>,
    bodies: &[FunctionLoc<'db>],
    enclosing_instances: &FxHashMap<TypeId<'db>, TypeId<'db>>,
) -> FxHashSet<TypeId<'db>> {
    let db = cx.db();
    let mut reads = FxHashSet::default();
    let mut supertypes = FxHashMap::default();
    for &func in bodies {
        let Some(class) = owner_of(cx, func) else {
            continue;
        };
        if !enclosing_instances.contains_key(&class) || is_static_member(cx, func) {
            continue;
        }
        let chain = enclosing_chain(class, enclosing_instances);
        let first = usize::from(is_constructor(cx, func));
        let body = vlie_hir::function_body(db, func);
        let inference = vlie_infer::inference(db, func);
        for (id, expr) in body.body.exprs.iter() {
            let target = match expr {
                Expr::This { qualifier: Some(_) } => inference.expr_types.get(id).and_then(|ty| {
                    let TypeKind::Applied { base, .. } = ty.kind(db) else {
                        return None;
                    };
                    chain.iter().position(|class| class == base)
                }),
                Expr::Path(_) | Expr::Call { receiver: None, .. } => {
                    let resolved = match expr {
                        Expr::Path(_) => inference.path_resolutions.get(id),
                        _ => inference.call_resolutions.get(id),
                    };
                    let Some(def) = resolved else {
                        continue;
                    };
                    let (DefKind::Field(member) | DefKind::Function(member)) = &def.kind else {
                        continue;
                    };
                    if !instance_member(cx, member) {
                        continue;
                    }
                    chain.iter().position(|&class| {
                        supertypes.entry(class).or_insert_with(|| supertype_closure(cx, class))
                            .contains(&member.owner)
                    })
                }
                _ => None,
            };
            if let Some(target) = target {
                reads.extend(chain.iter().take(target).skip(first).copied());
            }
        }
    }
    reads
}

/// Whether a resolved field or method has an instance receiver.
fn instance_member<'db>(cx: &SemanticContext<'db>, member: &MemberId<'db>) -> bool {
    let db = cx.db();
    if let Some(items) = vlie_hir::local_or_anon_members(db, member.owner) {
        return match items.get(member.index as usize) {
            Some(vlie_def::MemberItem::Field(field)) => !field.modifiers.contains(vlie_def::Modifiers::STATIC),
            Some(vlie_def::MemberItem::Method(method)) => !method.modifiers.contains(vlie_def::Modifiers::STATIC),
            _ => false,
        };
    }
    cx.type_decl(member.owner)
        .member(db, member.index)
        .is_some_and(|m| !m.modifiers.contains(vlie_def::Modifiers::STATIC))
}

/// The class the member `func` is a body of, including body classes.
fn owner_of<'db>(cx: &SemanticContext<'db>, func: FunctionLoc<'db>) -> Option<TypeId<'db>> {
    let db = cx.db();
    vlie_hir::inner_class_type_id(db, func)
        .or_else(|| vlie_resolve::enclosing_type_ids(db, func).first().copied())
}

/// The member of its class the body `func` belongs to.
fn member_of<'db>(
    cx: &SemanticContext<'db>,
    func: FunctionLoc<'db>,
) -> Option<vlie_def::MemberItem> {
    let db = cx.db();
    if func.inner_step(db).is_some() {
        return vlie_hir::inner_member_item(db, func);
    }
    let sf = db.lookup_file(func.file(db))?;
    let tree = vlie_def::queries::item_tree(db, sf);
    func.class_member(db, tree).cloned()
}

fn is_constructor(cx: &SemanticContext<'_>, func: FunctionLoc<'_>) -> bool {
    vlie_hir::is_default_constructor(cx.db(), func)
        || matches!(member_of(cx, func), Some(vlie_def::MemberItem::Constructor(_)))
}

/// Whether the member whose body `func` is is static, a static method,
/// initializer or field, where no enclosing instance exists.
fn is_static_member(cx: &SemanticContext<'_>, func: FunctionLoc<'_>) -> bool {
    let db = cx.db();
    if func.inner_step(db).is_some() {
        return vlie_hir::is_static_inner_member(db, func)
            || vlie_hir::anonymous_method_item(db, func)
                .is_some_and(|m| m.modifiers.contains(vlie_def::Modifiers::STATIC));
    }
    match member_of(cx, func) {
        Some(vlie_def::MemberItem::Method(m)) => m.modifiers.contains(vlie_def::Modifiers::STATIC),
        Some(vlie_def::MemberItem::Field(f)) => f.modifiers.contains(vlie_def::Modifiers::STATIC),
        Some(vlie_def::MemberItem::Initializer(i)) => i.is_static,
        Some(vlie_def::MemberItem::Constructor(_)) => false,
        // Only a default constructor supplies an instance without a member item.
        _ => !vlie_hir::is_default_constructor(db, func),
    }
}

/// The superclass of `class`, of any origin.
fn superclass<'db>(cx: &SemanticContext<'db>, class: TypeId<'db>) -> Option<TypeId<'db>> {
    let db = cx.db();
    vlie_infer::direct_supertypes(db, cx.view(), class)
        .into_iter()
        .find(|s| {
            vlie_hir::local_class_item(db, *s).map_or_else(
                || cx.type_decl(*s).kind(db).is_class_like(),
                |item| item.kind == vlie_def::ClassKind::Class,
            )
        })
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
