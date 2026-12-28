// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Scope and import resolution for Kotlin constant-evaluation intrinsics:
//! stdlib extensions, `kotlin.Char(Int)`, `Enum.name`, and `KCallable.name`.

use smol_str::SmolStr;
use vlie_def::{ImportItem, MemberDeclKind, TypeRef, queries::item_tree};
use vlie_hir::{Expr, ExprId};
use vlie_salsa::TypeId;
use vlie_types::PrimitiveType;
use vlie_types::constant::{Constant, UnsignedConstant};

use super::intrinsics::{
    byte_short_bitwise, byte_short_inv, floor_div, kotlin_mod, string_intrinsic_unary, trim_margin,
};
use super::{Evaluator, KotlinConstType, declared_type};
use crate::types::{PathResolution, ResolvedName};

impl<'a, 'db> Evaluator<'a, 'db> {
    /// Evaluates a receiver-less or package-qualified `kotlin.Char(code)` call
    /// (including import aliases such as `import kotlin.Char as MyChar`) when
    /// `IntrinsicConstEvaluation` is enabled and no non-stdlib callable shadows
    /// it.
    pub(super) fn eval_char_ctor(
        &mut self,
        at: ExprId<'db>,
        receiver: Option<ExprId<'db>>,
        method_name: &str,
        args: &[ExprId<'db>],
    ) -> Option<Constant> {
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
                let ty = TypeRef::named(Vec::new(), vlie_def::Name::new(method_name));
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
        let Constant::Int(code) = self.eval(*arg)? else {
            return None;
        };
        u16::try_from(code).ok().map(Constant::Char)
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
        if matches!(receiver, Constant::String(_))
            && let Some(canonical) =
                self.resolve_stdlib_extension(at, written_name, &["kotlin", "text"], true)
        {
            return string_intrinsic_unary(&canonical, receiver);
        }
        if matches!(receiver, Constant::Byte(_) | Constant::Short(_))
            && let Some(canonical) =
                self.resolve_stdlib_extension(at, written_name, &["kotlin", "experimental"], false)
            && canonical == "inv"
        {
            return byte_short_inv(receiver);
        }
        None
    }

    /// Evaluates a binary stdlib extension intrinsic whose identity is verified
    /// against written scopes and file imports.
    pub(super) fn eval_binary_extension(
        &self,
        at: ExprId<'db>,
        written_name: &str,
        receiver: &Constant,
        argument: &Constant,
    ) -> Option<Constant> {
        if self.has_floor_div_mod()
            && let Some(canonical) =
                self.resolve_stdlib_extension(at, written_name, &["kotlin"], true)
        {
            match canonical.as_str() {
                "floorDiv" => return floor_div(receiver, argument),
                "mod" => return kotlin_mod(receiver, argument),
                _ => {}
            }
        }
        if !self.intrinsic_const_eval() {
            return None;
        }
        if let (Constant::String(text), Constant::String(prefix)) = (receiver, argument)
            && let Some(canonical) =
                self.resolve_stdlib_extension(at, written_name, &["kotlin", "text"], true)
            && canonical == "trimMargin"
        {
            return trim_margin(text, prefix);
        }
        if matches!(receiver, Constant::Byte(_) | Constant::Short(_))
            && let Some(canonical) =
                self.resolve_stdlib_extension(at, written_name, &["kotlin", "experimental"], false)
        {
            return byte_short_bitwise(&canonical, receiver, argument);
        }
        None
    }

    /// Resolves `written_name` to the canonical stdlib function name in
    /// `expected_pkg` if and only if:
    /// 1. No non-`expected_pkg` declaration shadows it in written scopes.
    /// 2. Either an explicit import (with or without alias) targets
    ///    `expected_pkg.<canonical>`, or `expected_pkg` is in scope via
    ///    default imports, current package, or a star import (and no explicit
    ///    import from another package binds `written_name`).
    fn resolve_stdlib_extension(
        &self,
        at: ExprId<'db>,
        written_name: &str,
        expected_pkg: &[&str],
        default_imported: bool,
    ) -> Option<SmolStr> {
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
        let source = self.db.lookup_file(self.fim.file)?;
        let tree = item_tree(self.db, source);
        let mut star_imported = false;
        for import in &tree.imports {
            match import {
                ImportItem::Named { path, alias } => {
                    let bound = alias
                        .as_ref()
                        .map(|a| a.as_str())
                        .or_else(|| path.last().map(|n| n.as_str()));
                    if bound == Some(written_name) {
                        let pkg_len = expected_pkg.len();
                        if path.len() == pkg_len + 1
                            && path[..pkg_len]
                                .iter()
                                .zip(expected_pkg.iter())
                                .all(|(seg, exp)| seg.as_str() == *exp)
                        {
                            return Some(SmolStr::new(path[pkg_len].as_str()));
                        }
                        // Explicit import from another package shadows the
                        // default-imported stdlib extension.
                        return None;
                    }
                }
                ImportItem::Star { path } if package_segments_match(path, expected_pkg) => {
                    star_imported = true;
                }
                _ => {}
            }
        }
        let same_package = self
            .fim
            .package
            .as_ref()
            .is_some_and(|pkg| package_segments_match(pkg.segments(), expected_pkg));
        if default_imported || star_imported || same_package {
            Some(SmolStr::new(written_name))
        } else {
            None
        }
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
    /// `IntrinsicConstEvaluation` is enabled.
    pub(super) fn named_intrinsic(&mut self, receiver: ExprId<'db>) -> Option<Constant> {
        if let Expr::MethodRef {
            receiver: bound,
            type_ref,
            method_name,
            ..
        } = &self.bwsm.body.exprs[receiver]
        {
            return self.callable_ref_name(receiver, *bound, type_ref.as_ref(), method_name);
        }
        let (at, segments) = self.collect_path(receiver)?;
        let ResolvedName::Member {
            owner,
            member_index,
        } = self.resolve_segments(at, &segments)?
        else {
            return None;
        };
        let decl = vlie_def::type_decl_from(self.db, self.fim.file, owner);
        let members = decl.members(self.db);
        let member = members.iter().find(|m| m.member_index == member_index)?;
        if !matches!(member.kind, MemberDeclKind::EnumConstant { .. }) {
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
        Some(Constant::String(member.name.as_str().into()))
    }

    fn callable_ref_name(
        &mut self,
        at: ExprId<'db>,
        bound: Option<ExprId<'db>>,
        type_ref: Option<&TypeRef>,
        method_name: &SmolStr,
    ) -> Option<Constant> {
        if let Some(ty) = type_ref {
            let tid = crate::resolve_type_ref_to_id(self.db, self.fim, ty)?;
            return self
                .has_callable_on_type(at, tid, method_name)
                .then(|| Constant::String(method_name.clone().into()));
        }
        if let Some(bound) = bound {
            if let Some(tid) = self.resolve_type_path(bound) {
                return self
                    .has_callable_on_type(at, tid, method_name)
                    .then(|| Constant::String(method_name.clone().into()));
            }
            let val = self.eval(bound)?;
            let tid = self.builtin_type_id(&val)?;
            return self
                .has_callable_on_type(at, tid, method_name)
                .then(|| Constant::String(method_name.clone().into()));
        }
        let segments = [method_name.clone()];
        let names = self.resolve_segments_all(at, &segments)?;
        let [single] = names.as_slice() else {
            return None;
        };
        match single {
            ResolvedName::Type(_) => Some(Constant::String("<init>".into())),
            ResolvedName::Member { .. }
            | ResolvedName::TopLevelFn { .. }
            | ResolvedName::ScriptProperty { .. } => {
                Some(Constant::String(method_name.clone().into()))
            }
            _ => None,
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
            vec![vlie_def::Name::new("kotlin")],
            vlie_def::Name::new(name),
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

    pub(super) fn resolve_segments_all(
        &self,
        at: ExprId<'db>,
        segments: &[SmolStr],
    ) -> Option<smallvec::SmallVec<[ResolvedName<'db>; 1]>> {
        let scopes = &self.bwsm.scopes;
        let scope = scopes.expr_scopes.get(&at).copied().unwrap_or(scopes.root);
        let path = vlie_hir::Path {
            segments: segments.into(),
        };
        let PathResolution::Resolved(names) = crate::resolve_path(
            self.db,
            self.fim,
            self.func,
            self.bwsm,
            scope,
            &path,
            &crate::WrittenFacts,
        ) else {
            return None;
        };
        Some(names)
    }
}

fn package_segments_match(segments: &[vlie_def::Name], expected: &[&str]) -> bool {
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
