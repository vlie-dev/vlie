// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Scope and import resolution for Kotlin constant-evaluation intrinsics:
//! stdlib extensions, `kotlin.Char(Int)`, `Enum.name`, and `KCallable.name`.

use smol_str::SmolStr;
use vlie_item_tree::{ImportItem, TypeRef, queries::item_tree};
use vlie_declaration_types::MemberDeclKind;
use vlie_hir_queries::{Expr, ExprId};
use vlie_salsa::TypeId;
use vlie_type_model::PrimitiveType;
use vlie_type_model::constant::{Constant, UnsignedConstant};

use vlie_constant_evaluation::kotlin_intrinsics::{
    byte_short_bitwise, byte_short_inv, floor_div, kotlin_mod, string_intrinsic_unary, trim_margin,
};
use super::{Evaluator, KotlinConstType, declared_type};
use crate::types::{PathResolution, ResolvedName};

/// Result of resolving an `Enum.name` or `KCallable.name` intrinsic before
/// evaluating any bound receiver expression.
pub(super) enum NamedIntrinsic<'db> {
    /// Already resolved without evaluating a receiver expression.
    Value(Constant),
    /// Evaluate `bound` to a built-in constant, then verify the callable on
    /// that built-in type.
    BoundRef {
        bound: ExprId<'db>,
        method_ref: ExprId<'db>,
    },
}

struct StdlibCandidate<'a> {
    package: &'a [&'a str],
    default_imported: bool,
    names: &'a [&'a str],
}

const KOTLIN_TEXT_UNARY: &[StdlibCandidate<'static>] = &[StdlibCandidate {
    package: &["kotlin", "text"],
    default_imported: true,
    names: &[
        "uppercase",
        "lowercase",
        "trim",
        "trimStart",
        "trimEnd",
        "trimIndent",
        "trimMargin",
    ],
}];

const KOTLIN_EXPERIMENTAL_UNARY: &[StdlibCandidate<'static>] = &[StdlibCandidate {
    package: &["kotlin", "experimental"],
    default_imported: false,
    names: &["inv"],
}];

const KOTLIN_TEXT_TRIM_MARGIN: &[StdlibCandidate<'static>] = &[StdlibCandidate {
    package: &["kotlin", "text"],
    default_imported: true,
    names: &["trimMargin"],
}];

const KOTLIN_MOD_ONLY: &[StdlibCandidate<'static>] = &[StdlibCandidate {
    package: &["kotlin"],
    default_imported: true,
    names: &["mod"],
}];

const KOTLIN_INT_BINARY: &[StdlibCandidate<'static>] = &[StdlibCandidate {
    package: &["kotlin"],
    default_imported: true,
    names: &["floorDiv", "mod"],
}];

const KOTLIN_BYTE_SHORT_BINARY: &[StdlibCandidate<'static>] = &[
    StdlibCandidate {
        package: &["kotlin"],
        default_imported: true,
        names: &["floorDiv", "mod"],
    },
    StdlibCandidate {
        package: &["kotlin", "experimental"],
        default_imported: false,
        names: &["and", "or", "xor"],
    },
];

impl<'a, 'db> Evaluator<'a, 'db> {
    /// Returns the single code argument of a receiver-less or package-qualified
    /// `kotlin.Char(code)` call (including import aliases such as
    /// `import kotlin.Char as MyChar`) when `IntrinsicConstEvaluation` is
    /// enabled and no non-stdlib callable shadows it.
    pub(super) fn char_ctor_arg(
        &self,
        at: ExprId<'db>,
        receiver: Option<ExprId<'db>>,
        method_name: &str,
        args: &[ExprId<'db>],
    ) -> Option<ExprId<'db>> {
        if !self.intrinsic_const_eval() {
            return None;
        }
        let [arg] = args else {
            return None;
        };
        match receiver {
            Some(rec) => {
                let (_, segments) = self.collect_path(rec)?;
                if segments.len() != 1 || segments[0].as_str() != "kotlin" || method_name != "Char"
                {
                    return None;
                }
            }
            None => {
                // Reject when any non-`kotlin` callable shadows `method_name`
                // in written scope (local, member, top-level, or import).
                let site = self.use_site(at);
                let written = crate::resolve_extension_in_written_scopes(
                    self.db,
                    &site,
                    method_name,
                    &crate::WrittenFacts,
                    &|_| true,
                );
                if written.iter().any(|r| !self.is_in_package(r, &["kotlin"])) {
                    return None;
                }
                let ty = TypeRef::named(Vec::new(), vlie_item_tree::Name::new(method_name));
                let resolves_to_char = matches!(
                    declared_type(self.db, self.fim, &ty),
                    Some(KotlinConstType::Primitive(PrimitiveType::Char))
                ) || self.explicit_import_target(method_name)
                    == Some((vec!["kotlin"], "Char"));
                if !resolves_to_char {
                    return None;
                }
            }
        }
        Some(*arg)
    }

    /// Evaluates a unary stdlib extension intrinsic whose identity is verified
    /// against written scopes and file imports.
    pub(super) fn eval_unary_extension(
        &self,
        at: ExprId<'db>,
        written_name: &str,
        receiver: &Constant,
    ) -> Option<Constant> {
        if !self.intrinsic_const_eval() {
            return None;
        }
        match receiver {
            Constant::String(_) => {
                let (_, canonical) =
                    self.resolve_stdlib_extension(at, written_name, KOTLIN_TEXT_UNARY)?;
                string_intrinsic_unary(&canonical, receiver)
            }
            Constant::Byte(_) | Constant::Short(_) => {
                let (_, canonical) =
                    self.resolve_stdlib_extension(at, written_name, KOTLIN_EXPERIMENTAL_UNARY)?;
                (canonical == "inv")
                    .then(|| byte_short_inv(receiver))
                    .flatten()
            }
            _ => None,
        }
    }

    /// Evaluates a binary stdlib extension intrinsic whose identity is verified
    /// against written scopes and file imports. Gates on the receiver/argument
    /// variants before running scope resolution so each call resolves at most once.
    pub(super) fn eval_binary_extension(
        &self,
        at: ExprId<'db>,
        written_name: &str,
        receiver: &Constant,
        argument: &Constant,
    ) -> Option<Constant> {
        match receiver {
            Constant::String(text) => {
                if !self.intrinsic_const_eval() {
                    return None;
                }
                let Constant::String(prefix) = argument else {
                    return None;
                };
                let (_, canonical) =
                    self.resolve_stdlib_extension(at, written_name, KOTLIN_TEXT_TRIM_MARGIN)?;
                (canonical == "trimMargin")
                    .then(|| trim_margin(text.text()?, prefix.text()?))
                    .flatten()
            }
            Constant::Float(_) | Constant::Double(_) => {
                if !matches!(argument, Constant::Float(_) | Constant::Double(_)) {
                    return None;
                }
                let (_, canonical) =
                    self.resolve_stdlib_extension(at, written_name, KOTLIN_MOD_ONLY)?;
                (canonical == "mod")
                    .then(|| kotlin_mod(receiver, argument))
                    .flatten()
            }
            Constant::Int(_) | Constant::Long(_) => {
                if !matches!(
                    argument,
                    Constant::Byte(_) | Constant::Short(_) | Constant::Int(_) | Constant::Long(_)
                ) {
                    return None;
                }
                let (_, canonical) =
                    self.resolve_stdlib_extension(at, written_name, KOTLIN_INT_BINARY)?;
                match canonical.as_str() {
                    "floorDiv" => floor_div(receiver, argument),
                    "mod" => kotlin_mod(receiver, argument),
                    _ => None,
                }
            }
            Constant::Byte(_) | Constant::Short(_) => {
                let same_small = matches!(
                    (receiver, argument),
                    (Constant::Byte(_), Constant::Byte(_))
                        | (Constant::Short(_), Constant::Short(_))
                );
                let candidates = if self.intrinsic_const_eval() && same_small {
                    KOTLIN_BYTE_SHORT_BINARY
                } else if matches!(
                    argument,
                    Constant::Byte(_) | Constant::Short(_) | Constant::Int(_) | Constant::Long(_)
                ) {
                    KOTLIN_INT_BINARY
                } else {
                    return None;
                };
                let (pkg_idx, canonical) =
                    self.resolve_stdlib_extension(at, written_name, candidates)?;
                if pkg_idx == 0 {
                    match canonical.as_str() {
                        "floorDiv" => floor_div(receiver, argument),
                        "mod" => kotlin_mod(receiver, argument),
                        _ => None,
                    }
                } else {
                    byte_short_bitwise(&canonical, receiver, argument)
                }
            }
            _ => None,
        }
    }

    /// Resolves `written_name` against one or more stdlib packages in a single
    /// pass over the file's imports, invoking written-scope shadowing checks
    /// only when a candidate matches.
    fn resolve_stdlib_extension(
        &self,
        at: ExprId<'db>,
        written_name: &str,
        candidates: &[StdlibCandidate<'_>],
    ) -> Option<(usize, SmolStr)> {
        let source = self.db.lookup_file(self.fim.file)?;
        let tree = item_tree(self.db, source);
        let mut explicit_match: Option<(usize, SmolStr)> = None;
        let mut explicit_other = false;
        let mut star_matches: u8 = 0;

        for import in &tree.imports {
            match import {
                ImportItem::Named { path, alias } => {
                    let bound = alias
                        .as_ref()
                        .map(|a| a.as_str())
                        .or_else(|| path.last().map(|n| n.as_str()));
                    if bound == Some(written_name) {
                        for (idx, cand) in candidates.iter().enumerate() {
                            let pkg_len = cand.package.len();
                            if path.len() == pkg_len + 1
                                && package_segments_match(&path[..pkg_len], cand.package)
                                && cand.names.contains(&path[pkg_len].as_str())
                            {
                                explicit_match = Some((idx, SmolStr::new(path[pkg_len].as_str())));
                                break;
                            }
                        }
                        if explicit_match.is_none() {
                            explicit_other = true;
                        }
                        break;
                    }
                }
                ImportItem::Star { path } => {
                    for (idx, cand) in candidates.iter().enumerate() {
                        if package_segments_match(path, cand.package) {
                            star_matches |= 1u8 << idx;
                        }
                    }
                }
                _ => {}
            }
        }

        let (matched_idx, canonical) = if let Some(found) = explicit_match {
            found
        } else if explicit_other {
            return None;
        } else {
            let mut found = None;
            for (idx, cand) in candidates.iter().enumerate() {
                if !cand.names.contains(&written_name) {
                    continue;
                }
                let same_package = self
                    .fim
                    .package
                    .as_ref()
                    .is_some_and(|pkg| package_segments_match(pkg.segments(), cand.package));
                if cand.default_imported || (star_matches & (1u8 << idx)) != 0 || same_package {
                    found = Some((idx, SmolStr::new(written_name)));
                    break;
                }
            }
            found?
        };

        let expected_pkg = candidates[matched_idx].package;
        let site = self.use_site(at);
        let written = crate::resolve_extension_in_written_scopes(
            self.db,
            &site,
            written_name,
            &crate::WrittenFacts,
            &|_| true,
        );
        if written.iter().any(|r| !self.is_in_package(r, expected_pkg)) {
            return None;
        }
        Some((matched_idx, canonical))
    }

    fn explicit_import_target(
        &self,
        written_name: &str,
    ) -> Option<(Vec<&'static str>, &'static str)> {
        let source = self.db.lookup_file(self.fim.file)?;
        let tree = item_tree(self.db, source);
        for import in &tree.imports {
            if let ImportItem::Named { path, alias } = import {
                let bound = alias
                    .as_ref()
                    .map(|a| a.as_str())
                    .or_else(|| path.last().map(|n| n.as_str()));
                if bound == Some(written_name)
                    && path.len() == 2
                    && path[0].as_str() == "kotlin"
                    && path[1].as_str() == "Char"
                {
                    return Some((vec!["kotlin"], "Char"));
                }
            }
        }
        None
    }

    fn is_in_package(&self, resolved: &ResolvedName<'db>, expected_pkg: &[&str]) -> bool {
        match resolved {
            ResolvedName::TopLevelFn { file, .. } => self.db.lookup_file(*file).is_some_and(|sf| {
                item_tree(self.db, sf)
                    .package
                    .as_ref()
                    .is_some_and(|pkg| package_segments_match(pkg.segments(), expected_pkg))
            }),
            ResolvedName::Member { owner, .. }
            | ResolvedName::Extension {
                receiver: owner, ..
            } => package_matches(owner.fqn(self.db).package.as_str(), expected_pkg),
            _ => false,
        }
    }

    /// Evaluates `Enum.name` and `KCallable.name` when
    /// `IntrinsicConstEvaluation` is enabled, returning a deferred step when a
    /// bound callable reference needs its receiver expression evaluated.
    pub(super) fn named_intrinsic_step(
        &self,
        receiver: ExprId<'db>,
    ) -> Option<NamedIntrinsic<'db>> {
        if let Expr::MethodRef {
            receiver: bound,
            type_ref,
            method_name,
            ..
        } = &self.bwsm.body.exprs[receiver]
        {
            return self.callable_ref_step(receiver, *bound, type_ref.as_ref(), method_name);
        }
        let (at, segments) = self.collect_path(receiver)?;
        let ResolvedName::Member {
            owner,
            member_index,
        } = self.resolve_segments(at, &segments)?
        else {
            return None;
        };
        let decl = vlie_declaration_index::type_decl_from(self.db, self.fim.file, owner);
        let members = decl.members(self.db);
        let member = members.iter().find(|m| m.member_index == member_index)?;
        if !matches!(member.kind, MemberDeclKind::EnumConstant) {
            return None;
        }
        // A Java enum can declare its own `name` field that shadows
        // `kotlin.Enum.name`; that field is not a compile-time constant.
        if members.iter().any(|m| {
            m.name.as_str() == "name"
                && matches!(
                    m.kind,
                    MemberDeclKind::Field { .. } | MemberDeclKind::Property { .. }
                )
        }) {
            return None;
        }
        Some(NamedIntrinsic::Value(Constant::String(
            member.name.as_str().into(),
        )))
    }

    fn callable_ref_step(
        &self,
        at: ExprId<'db>,
        bound: Option<ExprId<'db>>,
        type_ref: Option<&TypeRef>,
        method_name: &SmolStr,
    ) -> Option<NamedIntrinsic<'db>> {
        if let Some(ty) = type_ref {
            let tid = self.resolve_type_ref_in_scope(ty)?;
            return self
                .has_callable_on_type(at, tid, method_name)
                .then(|| NamedIntrinsic::Value(Constant::String(method_name.clone().into())));
        }
        if let Some(bound) = bound {
            if let Some(tid) = self.resolve_type_path(bound) {
                return self
                    .has_callable_on_type(at, tid, method_name)
                    .then(|| NamedIntrinsic::Value(Constant::String(method_name.clone().into())));
            }
            return Some(NamedIntrinsic::BoundRef {
                bound,
                method_ref: at,
            });
        }
        let segments = [method_name.clone()];
        let names = self.resolve_segments_all(at, &segments)?;
        let [single] = names.as_slice() else {
            return None;
        };
        match single {
            ResolvedName::Type(_) => Some(NamedIntrinsic::Value(Constant::String("<init>".into()))),
            ResolvedName::Member { .. }
            | ResolvedName::TopLevelFn { .. }
            | ResolvedName::ScriptProperty { .. } => Some(NamedIntrinsic::Value(Constant::String(
                method_name.clone().into(),
            ))),
            _ => None,
        }
    }

    /// Completes a `BoundRef` step once `bound` has evaluated to `value`.
    pub(super) fn resolve_bound_callable_ref(
        &self,
        method_ref: ExprId<'db>,
        value: &Constant,
    ) -> Option<Constant> {
        let Expr::MethodRef { method_name, .. } = &self.bwsm.body.exprs[method_ref] else {
            return None;
        };
        let tid = self.builtin_type_id(value)?;
        self.has_callable_on_type(method_ref, tid, method_name)
            .then(|| Constant::String(method_name.clone().into()))
    }

    fn resolve_type_ref_in_scope(&self, ty: &TypeRef) -> Option<TypeId<'db>> {
        let enclosing = crate::enclosing_type_ids(self.db, self.func);
        match enclosing.first() {
            Some(&innermost) => {
                let class_path = &innermost.fqn(self.db).class_path;
                crate::resolve_type_ref_to_id_in_class_scope(self.db, self.fim, ty, class_path)
            }
            None => crate::resolve_type_ref_to_id(self.db, self.fim, ty),
        }
    }

    fn has_callable_on_type(&self, at: ExprId<'db>, owner: TypeId<'db>, name: &str) -> bool {
        let members = crate::members_over_type_closure(self.db, owner, name, self.fim.file);
        if !members.is_empty() {
            return members.len() == 1;
        }
        let site = self.use_site(at);
        let extensions =
            crate::resolve_extension_in_body(self.db, &site, name, &crate::WrittenFacts, &|_| true);
        extensions.len() == 1
    }

    fn resolve_type_path(&self, expr: ExprId<'db>) -> Option<TypeId<'db>> {
        let (at, segments) = self.collect_path(expr)?;
        match self.resolve_segments(at, &segments)? {
            ResolvedName::Type(tid) => Some(tid),
            _ => None,
        }
    }

    fn builtin_type_id(&self, value: &Constant) -> Option<TypeId<'db>> {
        let name = match value {
            Constant::Boolean(_) => "Boolean",
            Constant::Byte(_) => "Byte",
            Constant::Short(_) => "Short",
            Constant::Char(_) => "Char",
            Constant::Int(_) => "Int",
            Constant::Long(_) => "Long",
            Constant::Float(_) => "Float",
            Constant::Double(_) => "Double",
            Constant::String(_) => "String",
            Constant::Unsigned(u) => match u {
                UnsignedConstant::Byte(_) => "UByte",
                UnsignedConstant::Short(_) => "UShort",
                UnsignedConstant::Int(_) => "UInt",
                UnsignedConstant::Long(_) => "ULong",
            },
        };
        let ty = TypeRef::named(
            vec![vlie_item_tree::Name::new("kotlin")],
            vlie_item_tree::Name::new(name),
        );
        crate::resolve_type_ref_to_id(self.db, self.fim, &ty)
    }

    fn use_site(&self, at: ExprId<'db>) -> crate::UseSite<'a, 'db> {
        let scopes = &self.bwsm.scopes;
        let scope = scopes.expr_scopes.get(&at).copied().unwrap_or(scopes.root);
        crate::UseSite {
            func: self.func,
            body: self.bwsm,
            scope,
            imports: self.fim,
        }
    }

    pub(super) fn resolve_segments_raw(
        &self,
        at: ExprId<'db>,
        segments: &[SmolStr],
    ) -> PathResolution<'db> {
        let scopes = &self.bwsm.scopes;
        let scope = scopes.expr_scopes.get(&at).copied().unwrap_or(scopes.root);
        let path = vlie_hir_queries::Path {
            segments: segments.into(),
        };
        crate::resolve_path(
            self.db,
            self.fim,
            self.func,
            self.bwsm,
            scope,
            &path,
            &crate::WrittenFacts,
        )
    }

    pub(super) fn resolve_segments_all(
        &self,
        at: ExprId<'db>,
        segments: &[SmolStr],
    ) -> Option<smallvec::SmallVec<[ResolvedName<'db>; 1]>> {
        let PathResolution::Resolved(names) = self.resolve_segments_raw(at, segments) else {
            return None;
        };
        Some(names)
    }
}

fn package_segments_match(segments: &[vlie_item_tree::Name], expected: &[&str]) -> bool {
    segments.len() == expected.len()
        && segments
            .iter()
            .zip(expected.iter())
            .all(|(seg, exp)| seg.as_str() == *exp)
}

fn package_matches(pkg: &str, expected: &[&str]) -> bool {
    let mut parts = pkg.split('.').filter(|s| !s.is_empty());
    for &exp in expected {
        if parts.next() != Some(exp) {
            return false;
        }
    }
    parts.next().is_none()
}
