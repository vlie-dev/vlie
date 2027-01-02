// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! J11009 `PotentiallyAmbiguousOverload`: two member methods of a class that
//! a call passing an implicitly typed lambda can't choose between, which
//! javac checks at the class's declaration in its `overloads` lint
//! category, off by default.
//!
//! A class's member methods are the ones it declares, last declared first,
//! then those its superclass's closure brings, then each superinterface's,
//! the last named first; a method a nearer one overrides or hides is no
//! member (JLS 8.4.8). Among the members of one name, each method not yet
//! paired takes the first later one it is potentially ambiguous with, as
//! [`vlie_inference_bodies::potentially_ambiguous`] judges, unless a proper supertype
//! already has as members the two methods these are, override or hide, and
//! they are ambiguous there. A method the class declares under
//! `@SuppressWarnings("overloads")` takes no part. A member type that
//! doesn't resolve leaves its name unchecked.

use rustc_hash::{FxHashMap, FxHashSet};
use smol_str::{SmolStr, format_smolstr};
use vlie_diagnostics::{Diagnostic, DiagnosticKind};
use vlie_inference_bodies::{InheritedMethodClosure, MemberParameters};
use vlie_item_tree::{MemberItem, Name};
use vlie_parse_queries::SyntaxNode;
use vlie_salsa::{DeclOrigin, TypeId, WellKnownType};
use vlie_syntax_kind::SyntaxKind;

use vlie_analysis_semantic_context::semantic::anonymous_classes;
use vlie_analysis_semantic_context::semantic::common::class_item_of;
use vlie_analysis_semantic_context::semantic::common::declared_class;
use vlie_analysis_semantic_context::semantic::{SemanticCheck, SemanticContext, SemanticVisitor};

/// J11009 at a declaration with member overloads that an implicitly typed
/// lambda cannot disambiguate.
pub struct PotentiallyAmbiguousOverloadCheck;

impl SemanticCheck for PotentiallyAmbiguousOverloadCheck {
    fn name(&self) -> &'static str {
        "PotentiallyAmbiguousOverloadCheck"
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::PotentiallyAmbiguousOverload]
    }

    fn visitor(&self) -> Box<dyn SemanticVisitor> {
        Box::new(PotentiallyAmbiguousOverloadVisitor)
    }
}

struct PotentiallyAmbiguousOverloadVisitor;

impl SemanticVisitor for PotentiallyAmbiguousOverloadVisitor {
    fn interested_kinds(&self) -> &'static [SyntaxKind] {
        &[
            SyntaxKind::CLASS_DECL,
            SyntaxKind::INTERFACE_DECL,
            SyntaxKind::ENUM_DECL,
            SyntaxKind::RECORD_DECL,
        ]
    }

    fn visit(&mut self, node: &SyntaxNode, cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
        const KIND: DiagnosticKind = DiagnosticKind::PotentiallyAmbiguousOverload;
        if !cx.check_enabled(KIND) {
            return;
        }
        vlie_runtime::counters::record_check(KIND);
        let Some(class) = declared_class(cx, node) else {
            return;
        };
        let db = cx.db();
        match class.origin(db) {
            DeclOrigin::Source(file) => {
                if db.lookup_file(file) != Some(cx.file()) {
                    return;
                }
                let Some(item) = class_item_of(cx, class) else {
                    return;
                };
                // A local class's name can resolve to another class of that
                // name; only the class this declaration declares is checked
                // here.
                let names = vlie_hir_queries::decl_name_ranges(db, cx.file());
                let declares_it = node
                    .children()
                    .find(|c| c.kind() == SyntaxKind::NAME)
                    .zip(names.get(item.ast_id.0 as usize))
                    .is_some_and(|(name, range)| name.text_range().contains_range(*range));
                if !declares_it {
                    return;
                }
                let own_name = |index: u32| match item.members.get(index as usize) {
                    Some(MemberItem::Method(f)) => names.get(f.ast_id.0 as usize).copied(),
                    _ => None,
                };
                check_class(cx, class, declaration_keyword(node), &own_name, out);
            }
            DeclOrigin::Local { file, .. } => {
                if db.lookup_file(file) != Some(cx.file()) {
                    return;
                }
                let body = node
                    .children()
                    .find(|c| matches!(c.kind(), SyntaxKind::CLASS_BODY | SyntaxKind::ENUM_BODY));
                let members = vlie_hir_queries::local_or_anon_members(db, class);
                let names = local_or_anon_method_names(body.as_ref(), members.as_deref());
                let own_name = |index: u32| names.get(&index).copied();
                check_class(cx, class, declaration_keyword(node), &own_name, out);
            }
            _ => {}
        }
    }

    fn finish(&mut self, cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
        const KIND: DiagnosticKind = DiagnosticKind::PotentiallyAmbiguousOverload;
        if !cx.check_enabled(KIND) {
            return;
        }
        let db = cx.db();
        for anonymous in anonymous_classes(cx) {
            vlie_runtime::counters::record_check(KIND);
            let body = anonymous
                .declaration
                .children()
                .find(|c| c.kind() == SyntaxKind::CLASS_BODY);
            let members = vlie_hir_queries::local_or_anon_members(db, anonymous.class);
            let names = local_or_anon_method_names(body.as_ref(), members.as_deref());
            let own_name = |index: u32| names.get(&index).copied();
            check_class(cx, anonymous.class, Some(anonymous.at), &own_name, out);
        }
    }
}

/// Checks one class, interface, enum, record, local type, or anonymous class
/// for potentially ambiguous overloads, reporting declared methods at
/// `own_name(index)` and inherited pairs at `fallback_at`.
fn check_class<'db>(
    cx: &SemanticContext<'db>,
    class: TypeId<'db>,
    fallback_at: Option<rowan::TextRange>,
    own_name: &dyn Fn(u32) -> Option<rowan::TextRange>,
    out: &mut Vec<Diagnostic>,
) {
    const KIND: DiagnosticKind = DiagnosticKind::PotentiallyAmbiguousOverload;
    let Some(closure) = Closure::of(cx, class) else {
        return;
    };
    let suppressions = vlie_analysis_suppression::suppression::suppressions(cx.db(), cx.file());
    let suppressed = |index: u32| {
        own_name(index).is_some_and(|range| {
            vlie_analysis_suppression::suppression::silenced_at(
                &suppressions,
                KIND,
                range.start(),
                KIND.default_severity(),
            )
        })
    };
    for name in &closure.repeated {
        let Some(members) = closure.members_named(cx, class, name) else {
            continue;
        };
        let candidates: Vec<&Member<'_>> = members
            .iter()
            .filter(|m| m.owner != class || !suppressed(m.index))
            .collect();
        let mut paired = vec![false; candidates.len()];
        for i in 0..candidates.len() {
            if paired[i] {
                continue;
            }
            for j in i + 1..candidates.len() {
                let (a, b) = (candidates[i], candidates[j]);
                if paired[j]
                    || !vlie_inference_bodies::potentially_ambiguous(cx.db(), &a.params, &b.params)
                    || closure.supertype_is_responsible(cx, class, name, a, b)
                {
                    continue;
                }
                paired[i] = true;
                paired[j] = true;
                let at = if a.owner == class {
                    own_name(a.index)
                } else {
                    fallback_at
                };
                if let Some(at) = at {
                    out.push(Diagnostic::with_args(
                        KIND,
                        at,
                        [
                            display_method(cx, name, &a.params),
                            display_owner(cx, a.owner),
                            display_method(cx, name, &b.params),
                            display_owner(cx, b.owner),
                        ],
                    ));
                }
                break;
            }
        }
    }
}

/// Pair methods of each name by source order, preserving the ordinal
/// among overloads even when a different name has a recovery node.
fn local_or_anon_method_names(
    body: Option<&SyntaxNode>,
    members: Option<&[MemberItem]>,
) -> FxHashMap<u32, rowan::TextRange> {
    let mut names = FxHashMap::default();
    let (Some(body), Some(members)) = (body, members) else {
        return names;
    };
    let mut ranges = FxHashMap::default();
    for method in body
        .children()
        .filter(|c| c.kind() == SyntaxKind::METHOD_DECL)
    {
        let Some(ident) = method
            .children()
            .find(|c| c.kind() == SyntaxKind::NAME)
            .and_then(|name| {
                name.children_with_tokens()
                    .filter_map(|e| e.into_token())
                    .find(|t| t.kind() == SyntaxKind::IDENT)
            })
        else {
            continue;
        };
        ranges
            .entry(Name::new(ident.text()))
            .or_insert_with(std::collections::VecDeque::new)
            .push_back(ident.text_range());
    }
    for (index, member) in members.iter().enumerate() {
        if let MemberItem::Method(f) = member
            && let Some(range) = ranges.get_mut(&f.name).and_then(|group| group.pop_front())
        {
            names.insert(index as u32, range);
        }
    }
    names
}

/// One member method of a class: where it is declared, and its parameter
/// types read as a member of that class.
struct Member<'db> {
    owner: TypeId<'db>,
    index: u32,
    params: MemberParameters<'db>,
}

/// Overload-specific operations on a shared class closure.
struct Closure<'db> {
    set: std::sync::Arc<InheritedMethodClosure<'db>>,
    repeated: Vec<Name>,
    by_name: FxHashMap<Name, Vec<usize>>,
}

impl<'db> Closure<'db> {
    fn of(cx: &SemanticContext<'db>, class: TypeId<'db>) -> Option<Self> {
        let set = vlie_inference_bodies::inherited_method_closure(cx.db(), cx.view(), class);
        if !set.complete {
            return None;
        }
        let order: FxHashMap<_, _> = set
            .overload_order()
            .enumerate()
            .map(|(i, owner)| (owner, i))
            .collect();
        let mut repeated = Vec::new();
        let mut by_name = FxHashMap::default();
        for (index, method) in set.methods.iter().enumerate() {
            let group = by_name.entry(method.name.clone()).or_insert_with(Vec::new);
            // javac pairs names in the order of the second occurrence.
            if group.len() == 1 {
                repeated.push(method.name.clone());
            }
            group.push(index);
        }
        for group in by_name.values_mut() {
            group.sort_by_key(|&index| {
                order
                    .get(&set.methods[index].owner)
                    .copied()
                    .unwrap_or(usize::MAX)
            });
        }
        Some(Self {
            set,
            repeated,
            by_name,
        })
    }

    /// The member methods named `name` of `class`, whose closure this is,
    /// read as its members: a method whose parameters have the erasures of
    /// an earlier one's is overridden or hidden by it. `None` when one's
    /// parameter types can't be read.
    fn members_named(
        &self,
        cx: &SemanticContext<'db>,
        class: TypeId<'db>,
        name: &Name,
    ) -> Option<Vec<Member<'db>>> {
        let fim = cx.import_map();
        let mut members: Vec<Member<'db>> = Vec::new();
        let mut seen = FxHashSet::default();
        for &index in self.by_name.get(name).into_iter().flatten() {
            let m = &self.set.methods[index];
            let params =
                vlie_inference_bodies::member_parameters(cx.db(), &fim, class, m.owner, m.index)?;
            // As in same_parameter_erasures, an unreadable erasure can
            // never identify an earlier signature.
            let erased: Option<Vec<_>> = params
                .types
                .iter()
                .map(|&ty| vlie_inference_bodies::parameter_erasure(cx.db(), cx.view(), ty))
                .collect();
            if let Some(key) = erased
                && !seen.insert(key)
            {
                continue;
            }
            members.push(Member {
                owner: m.owner,
                index: m.index,
                params,
            });
        }
        Some(members)
    }

    /// Whether a proper supertype has as members the methods `a` and `b`
    /// are, override or hide, and they are already potentially ambiguous as
    /// its members, so the pair is that supertype's to report. A supertype
    /// whose members can't be read is taken to be.
    fn supertype_is_responsible(
        &self,
        cx: &SemanticContext<'db>,
        class: TypeId<'db>,
        name: &Name,
        a: &Member<'db>,
        b: &Member<'db>,
    ) -> bool {
        let fim = cx.import_map();
        for &sid in self.set.order.iter().skip(1) {
            if sid.is(cx.db(), WellKnownType::JavaLangObject) {
                continue;
            }
            let Some(closure) = Closure::of(cx, sid) else {
                return true;
            };
            let Some(members) = closure.members_named(cx, sid, name) else {
                return true;
            };
            let counterpart = |m: &Member<'db>| -> Option<Option<usize>> {
                for (i, s) in members.iter().enumerate() {
                    let seen_from_class = vlie_inference_bodies::member_parameters(
                        cx.db(),
                        &fim,
                        class,
                        s.owner,
                        s.index,
                    )?;
                    if vlie_inference_bodies::same_parameter_erasures(
                        cx.db(),
                        &seen_from_class,
                        &m.params,
                    ) {
                        return Some(Some(i));
                    }
                }
                Some(None)
            };
            let (Some(sa), Some(sb)) = (counterpart(a), counterpart(b)) else {
                return true;
            };
            if let (Some(sa), Some(sb)) = (sa, sb)
                && sa != sb
                && vlie_inference_bodies::potentially_ambiguous(
                    cx.db(),
                    &members[sa].params,
                    &members[sb].params,
                )
            {
                return true;
            }
        }
        false
    }
}

/// The keyword that introduces the declaration `node`: `class`,
/// `interface`, `enum`, or the contextual `record`.
fn declaration_keyword(node: &SyntaxNode) -> Option<rowan::TextRange> {
    node.children_with_tokens()
        .filter_map(|e| e.into_token())
        .find(|t| {
            matches!(
                t.kind(),
                SyntaxKind::CLASS_KW
                    | SyntaxKind::INTERFACE_KW
                    | SyntaxKind::ENUM_KW
                    | SyntaxKind::IDENT
            )
        })
        .map(|t| t.text_range())
}

/// A method as `name(T, U...)`, its parameter types as members of the class.
fn display_method(cx: &SemanticContext<'_>, name: &Name, params: &MemberParameters<'_>) -> SmolStr {
    let printer = vlie_inference_bodies::TypePrinter::new(cx.db())
        .with_kotlin_style(false)
        .with_short_names(true);
    let count = params.types.len();
    let shown: Vec<String> = params
        .types
        .iter()
        .enumerate()
        .map(|(i, t)| match t.kind(cx.db()) {
            vlie_type_model::TypeKind::Array(element) if params.varargs && i + 1 == count => {
                format!("{}...", printer.display_type(*element))
            }
            _ => printer.display_type(*t),
        })
        .collect();
    smol_str::format_smolstr!("{}({})", name.as_str(), shown.join(", "))
}

/// The declaring type of a method, by its class path (`Outer.Inner`), or
/// `<anonymous Base>` for an anonymous class.
fn display_owner(cx: &SemanticContext<'_>, owner: TypeId<'_>) -> SmolStr {
    let db = cx.db();
    if matches!(owner.origin(db), DeclOrigin::Anonymous { .. }) {
        let base = vlie_hir_queries::declaring_body(db, owner)
            .and_then(|(func, index)| {
                let body = vlie_hir_queries::function_body(db, func);
                let info = body.body.anonymous_classes.get(index as usize)?;
                match info.base_type.unannotated() {
                    vlie_item_tree::TypeRef::Named { name, .. } => Some(name.as_str().to_owned()),
                    _ => None,
                }
            })
            .unwrap_or_default();
        return if base.is_empty() {
            SmolStr::new_static("<anonymous>")
        } else {
            format_smolstr!("<anonymous {base}>")
        };
    }
    let fqn = owner.fqn(db);
    SmolStr::new(
        fqn.class_path
            .iter()
            .map(|s| s.as_str())
            .collect::<Vec<_>>()
            .join("."),
    )
}
