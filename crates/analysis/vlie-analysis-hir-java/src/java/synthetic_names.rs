// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! J05016: the field an inner class gets for its enclosing instance clashes
//! with a field a superclass declares (`Lower.checkConflicts`).
//!
//! javac's `Lower` gives every inner class, a member class that isn't
//! static or a local or anonymous class in an instance context, a synthetic
//! field `this$N` when it has an accessible enclosing instance
//! (`Lower.makeOuterThisVarSymbol`).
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
//! the accessible enclosing-instance chain to the receiver of qualified
//! `this` and `super`, bare instance member names and unqualified calls,
//! and the implicit instances passed to inner-class creations, constructor
//! references and superclass constructor calls. Private members are not
//! inherited, hidden fields are excluded by name resolution, and package
//! access must survive each inheritance step. Early construction contexts
//! skip the instance under construction. Simple constant-variable reads
//! and constant conditional branches pruned by Lower use no field. A
//! constructor uses its enclosing-instance parameter for the first link
//! in its chain and fields for the rest. Unresolved target types and uses
//! for which inference records no receiver are unobserved.

use rustc_hash::{FxHashMap, FxHashSet};
use smol_str::SmolStr;
use vlie_analysis_declarations_java::construction::early_construction_context;
use vlie_analysis_hir_context::HirFileCheck;
use vlie_analysis_semantic_context::semantic::SemanticContext;
use vlie_analysis_semantic_context::semantic::common::declared_class;
use vlie_core::JavaVersion;
use vlie_diagnostics::{Diagnostic, DiagnosticKind};
use vlie_hir_queries::FunctionLoc;
use vlie_salsa::{DeclOrigin, TypeId, WellKnownType};
use vlie_syntax_kind::SyntaxKind;
use vlie_type_model::{Nullability, Type, TypeKind};

mod reads;
use self::reads::{enclosing_chain, enclosing_reads, is_constructor, is_static_member, owner_of};

/// J05016 for an inner class's kept enclosing-instance field that a field of
/// a superclass clashes with.
pub(super) struct SyntheticNameConflictCheck;

impl HirFileCheck for SyntheticNameConflictCheck {
    fn name(&self) -> &'static str {
        "SyntheticNameConflictCheck"
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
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
            .chain(vlie_hir_queries::file_field_initializers(db, file))
            .collect();
        let root = cx.cst_root();
        let mut candidates = Vec::new();

        // Member classes, which the item tree declares.
        for node in root
            .descendants()
            .filter(|n| n.kind() == SyntaxKind::CLASS_DECL)
        {
            let Some(class) = declared_class(cx, &node) else {
                continue;
            };
            if !matches!(class.origin(db), DeclOrigin::Source(_)) {
                continue;
            }
            let Some(enclosing) =
                vlie_declaration_index::enclosing_instance_class_in(db, cx.view(), class)
            else {
                continue;
            };
            let Some(at) = vlie_parse_queries::positioning::declaration_keyword(&node) else {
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
            let body = vlie_hir_queries::function_body(db, declaring);
            if body.body.local_classes.is_empty() && body.body.anonymous_classes.is_empty() {
                continue;
            }
            let static_context = is_static_member(cx, declaring);
            for (index, info) in body.body.local_classes.iter().enumerate() {
                let index = index as u32;
                let member =
                    info.parent_local_index.is_some() || info.parent_anonymous_index.is_some();
                if (!member && static_context)
                    || info.declaration_site.kind() != SyntaxKind::CLASS_DECL
                {
                    continue;
                }
                let Some(class) =
                    vlie_hir_queries::local_class_type_id(db, &body.body, declaring, index)
                else {
                    continue;
                };
                if !vlie_hir_queries::is_inner_body_class(db, class) {
                    continue;
                }
                let Some(enclosing) = vlie_inference_bodies::lexically_enclosing_class(db, class)
                else {
                    continue;
                };
                let Some(at) = info
                    .declaration_site
                    .node_in_file(&root, vlie_hir_queries::body_base_offset(db, declaring))
                    .and_then(|n| vlie_parse_queries::positioning::declaration_keyword(&n))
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
                let class = vlie_hir_queries::anonymous_class_type_id(db, declaring, index);
                let Some(enclosing) = vlie_inference_bodies::lexically_enclosing_class(db, class)
                else {
                    continue;
                };
                // javac's tree of an anonymous class stands at its body's `{`.
                let Some(at) = info
                    .declaration_site
                    .as_ref()
                    .and_then(|site| {
                        site.node_in_file(&root, vlie_hir_queries::body_base_offset(db, declaring))
                    })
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
        if candidates.is_empty() {
            return;
        }
        // A body class declared in an early construction context cannot
        // capture the instance under construction (Lower's
        // innermostAccessibleEnclosingClass). Normalize the lexical edges
        // before any field depth or receiver lookup uses them.
        let early = early_constructor_ranges(cx, &bodies, &root);
        let lexical: FxHashMap<_, _> = candidates
            .iter()
            .map(|candidate| (candidate.class, candidate.enclosing))
            .collect();
        candidates.retain_mut(|candidate| {
            let mut seen = FxHashSet::default();
            while early.get(&candidate.enclosing).is_some_and(|ranges| {
                ranges
                    .iter()
                    .any(|range| range.contains_range(candidate.at))
            }) {
                if !seen.insert(candidate.enclosing) {
                    return false;
                }
                let Some(&next) = lexical.get(&candidate.enclosing) else {
                    return false;
                };
                candidate.enclosing = next;
            }
            true
        });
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
            let clashes = field_clashes(cx, class, &name, self.enclosing);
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
        let local_members = vlie_hir_queries::local_or_anon_members(db, self.class);
        let decl = cx.type_decl(self.class);
        while if let Some(members) = &local_members {
            members.iter().any(|member| match member {
                vlie_item_tree::MemberItem::Field(field) => field.name.as_str() == name,
                vlie_item_tree::MemberItem::Method(method) => method.name.as_str() == name,
                vlie_item_tree::MemberItem::Nested(class) => {
                    class.name.as_ref().is_some_and(|n| n.as_str() == name)
                }
                _ => false,
            })
        } else {
            decl.members(db)
                .iter()
                .any(|member| member.name.as_str() == name)
        } {
            name.push('$');
        }
        SmolStr::new(name)
    }
}

/// Compare the declared field's erasure, independent of the subclass's
/// instantiation of its type parameters (JLS 4.6, Lower.checkConflicts).
fn field_clashes<'db>(
    cx: &SemanticContext<'db>,
    class: TypeId<'db>,
    name: &str,
    enclosing: TypeId<'db>,
) -> bool {
    let db = cx.db();
    let fim = cx.import_map();
    let matches = |ty| {
        vlie_inference_bodies::parameter_erasure(db, cx.view(), ty)
            .and_then(|ty| class_of_type(db, ty))
            == Some(enclosing)
    };
    if let Some(members) = vlie_hir_queries::local_or_anon_members(db, class) {
        return members.iter().any(|member| match member {
            vlie_item_tree::MemberItem::Field(field) if field.name.as_str() == name => {
                matches(vlie_inference_bodies::resolve_body_class_member_type(
                    db,
                    cx.view(),
                    &fim,
                    class,
                    &field.type_ref,
                ))
            }
            _ => false,
        });
    }
    let receiver = Type::new(
        db,
        TypeKind::Applied {
            base: class,
            args: Box::new([]),
            outer: None,
        },
        Nullability::NotNull,
    );
    cx.type_decl(class).members(db).iter().any(|member| {
        matches!(
            member.kind,
            vlie_declaration_types::MemberDeclKind::Field { .. }
        ) && member.name.as_str() == name
            && vlie_inference_bodies::member_field_type(
                db,
                &fim,
                receiver,
                class,
                member.member_index,
            )
            .is_some_and(matches)
    })
}

fn class_of_type<'db>(db: &'db dyn vlie_salsa::Db, ty: Type<'db>) -> Option<TypeId<'db>> {
    match ty.kind(db) {
        TypeKind::Applied { base, .. } => Some(*base),
        _ => None,
    }
}

/// The ranges in which each constructor's own instance is inaccessible.
fn early_constructor_ranges<'db>(
    cx: &SemanticContext<'db>,
    bodies: &[FunctionLoc<'db>],
    root: &vlie_parse_queries::SyntaxNode,
) -> FxHashMap<TypeId<'db>, Vec<rowan::TextRange>> {
    let db = cx.db();
    let mut ranges: FxHashMap<_, Vec<_>> = FxHashMap::default();
    for &func in bodies {
        if !is_constructor(cx, func) {
            continue;
        }
        let body = vlie_hir_queries::function_body(db, func);
        let Some(block) = body
            .body
            .body_expr
            .and_then(|id| body.source_map.expr_source(id))
            .and_then(|ptr| ptr.as_ref())
            .and_then(|ptr| ptr.node_in_file(root, vlie_hir_queries::body_base_offset(db, func)))
        else {
            continue;
        };
        let Some((_, early)) = early_construction_context(&block) else {
            continue;
        };
        if let Some(class) = owner_of(cx, func) {
            ranges
                .entry(class)
                .or_default()
                .extend(early.iter().map(|n| n.text_range()));
        }
    }
    ranges
}

/// The superclass of `class`, of any origin.
fn superclass<'db>(cx: &SemanticContext<'db>, class: TypeId<'db>) -> Option<TypeId<'db>> {
    let db = cx.db();
    vlie_inference_bodies::direct_supertypes(db, cx.view(), class)
        .into_iter()
        .find(|s| {
            vlie_hir_queries::local_class_item(db, *s).map_or_else(
                || cx.type_decl(*s).kind(db).is_class_like(),
                |item| item.kind == vlie_item_tree::ClassKind::Class,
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
            stack.extend(vlie_inference_bodies::direct_supertypes(
                db,
                cx.view(),
                current,
            ));
        }
    }
    seen
}

/// Whether `class` is `java.io.Serializable` or a subtype of it
/// (`Resolve.isSerializable`).
fn is_serializable<'db>(cx: &SemanticContext<'db>, class: TypeId<'db>) -> bool {
    let db = cx.db();
    supertype_closure(cx, class)
        .iter()
        .any(|t| t.is(db, WellKnownType::JavaIoSerializable))
}
