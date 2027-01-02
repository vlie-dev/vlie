// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Scope and import resolution for Kotlin constant-evaluation intrinsics:
//! stdlib extensions, `kotlin.Char(Int)`, `Enum.name`, and `KCallable.name`.

use smol_str::SmolStr;
use vlie_declaration_index::KotlinApiUseSite;
use vlie_declaration_types::{DeclKind, MemberDeclKind};
use vlie_hir_queries::{Expr, ExprId};
use vlie_item_tree::{ImportItem, Item, Modifiers, TypeRef, Visibility, queries::item_tree};
use vlie_salsa::{DeclOrigin, TypeId};
use vlie_type_model::constant::{Constant, UnsignedConstant};

use super::applicability::IntrinsicCall;
use super::{Evaluator, KotlinConstType, builtin_const_type, class_in_scope};
use crate::types::{PathResolution, ResolvedName};
use vlie_constant_evaluation::kotlin_intrinsics::{
    byte_short_bitwise, byte_short_inv, floor_div, kotlin_mod, string_intrinsic_unary, trim_margin,
};

type Names<'db> = smallvec::SmallVec<[ResolvedName<'db>; 1]>;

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

/// An intrinsic an import gives the name that is written.
struct ImportedIntrinsic {
    /// Its package among the candidates.
    index: usize,
    declared_name: SmolStr,
    /// An import names it, which goes before the declarations of the package.
    is_named: bool,
    /// An import gives the name to another declaration too.
    has_rival: bool,
}

const KOTLIN_CHAR: &[StdlibCandidate<'static>] = &[StdlibCandidate {
    package: &["kotlin"],
    default_imported: true,
    names: &["Char"],
}];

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
    /// The code argument of a call that can be one of `kotlin.Char(Int)`: by
    /// its qualified name, its own name or that of an import alias. For a call
    /// without a receiver, [`Self::char_is_hidden`] says whether it is.
    pub(super) fn char_code_arg(
        &self,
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
        let is_named = match receiver {
            Some(receiver) => method_name == "Char" && self.is_package_kotlin(receiver),
            None => self.imported_intrinsic(method_name, KOTLIN_CHAR).is_some(),
        };
        is_named.then_some(*arg)
    }

    /// Whether `expr` is the name `kotlin`, and no declaration has it.
    fn is_package_kotlin(&self, expr: ExprId<'db>) -> bool {
        self.collect_path(expr).is_some_and(|(at, segments)| {
            segments == ["kotlin"] && self.can_be_package(at, &segments)
        })
    }

    /// Whether no declaration has the name `segments` at `at`, which it would
    /// have before a package does.
    fn can_be_package(&self, at: ExprId<'db>, segments: &[SmolStr]) -> bool {
        match self.resolve_segments_raw(at, segments) {
            PathResolution::Resolved(names) => names
                .iter()
                .all(|name| matches!(name, ResolvedName::Package(_))),
            _ => true,
        }
    }

    /// Whether another declaration takes the call `at` of `Char` with the
    /// value `code` of the argument `arg`.
    pub(super) fn char_is_hidden(
        &self,
        at: ExprId<'db>,
        arg: ExprId<'db>,
        code: &Constant,
    ) -> bool {
        let Expr::Call {
            receiver: None,
            method_name,
            ..
        } = &self.bwsm.body.exprs[at]
        else {
            return false;
        };
        let call = IntrinsicCall {
            at,
            receiver: None,
            argument: Some((arg, code)),
        };
        let class = self
            .class_of_name(method_name)
            .filter(|&class| builtin_const_type(self.db, class).is_none());
        if let Some(class) = class {
            return self.takes_construction(class, &call);
        }
        self.imported_intrinsic(method_name, KOTLIN_CHAR)
            .is_none_or(|found| self.is_hidden(at, method_name, &found, &["kotlin"], &call))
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
        let call = IntrinsicCall {
            at,
            receiver: Some(receiver),
            argument: None,
        };
        match receiver {
            Constant::String(_) => {
                let (_, canonical) =
                    self.resolve_stdlib_extension(at, written_name, KOTLIN_TEXT_UNARY, &call)?;
                string_intrinsic_unary(&canonical, receiver)
            }
            Constant::Byte(_) | Constant::Short(_) => {
                let (_, canonical) = self.resolve_stdlib_extension(
                    at,
                    written_name,
                    KOTLIN_EXPERIMENTAL_UNARY,
                    &call,
                )?;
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
        argument_expr: ExprId<'db>,
        argument: &Constant,
    ) -> Option<Constant> {
        let call = IntrinsicCall {
            at,
            receiver: Some(receiver),
            argument: Some((argument_expr, argument)),
        };
        match receiver {
            Constant::String(text) => {
                if !self.intrinsic_const_eval() {
                    return None;
                }
                let Constant::String(prefix) = argument else {
                    return None;
                };
                let (_, canonical) = self.resolve_stdlib_extension(
                    at,
                    written_name,
                    KOTLIN_TEXT_TRIM_MARGIN,
                    &call,
                )?;
                (canonical == "trimMargin")
                    .then(|| trim_margin(text.text()?, prefix.text()?))
                    .flatten()
            }
            Constant::Float(_) | Constant::Double(_) => {
                if !matches!(argument, Constant::Float(_) | Constant::Double(_)) {
                    return None;
                }
                let (_, canonical) =
                    self.resolve_stdlib_extension(at, written_name, KOTLIN_MOD_ONLY, &call)?;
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
                    self.resolve_stdlib_extension(at, written_name, KOTLIN_INT_BINARY, &call)?;
                match canonical.as_str() {
                    "floorDiv" => floor_div(receiver, argument),
                    "mod" => kotlin_mod(receiver, argument),
                    _ => None,
                }
            }
            Constant::Byte(_) | Constant::Short(_) => {
                // An `Int` literal takes the type the bitwise operators need.
                let same = self.in_type(argument_expr, argument, KotlinConstType::of(receiver));
                let candidates = if self.intrinsic_const_eval() && same.is_some() {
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
                    self.resolve_stdlib_extension(at, written_name, candidates, &call)?;
                if pkg_idx == 0 {
                    match canonical.as_str() {
                        "floorDiv" => floor_div(receiver, argument),
                        "mod" => kotlin_mod(receiver, argument),
                        _ => None,
                    }
                } else {
                    byte_short_bitwise(&canonical, receiver, &same?)
                }
            }
            _ => None,
        }
    }

    /// The stdlib extension among `candidates` that takes `call` under
    /// `written_name`: the index of its package and its declared name.
    fn resolve_stdlib_extension(
        &self,
        at: ExprId<'db>,
        written_name: &str,
        candidates: &[StdlibCandidate<'_>],
        call: &IntrinsicCall<'_, 'db>,
    ) -> Option<(usize, SmolStr)> {
        let found = self.imported_intrinsic(written_name, candidates)?;
        let package = candidates[found.index].package;
        (!self.is_hidden(at, written_name, &found, package, call))
            .then_some((found.index, found.declared_name))
    }

    /// Finds `written_name` among the imports of the file and the default
    /// ones in a single pass, without a look at other declarations.
    fn imported_intrinsic(
        &self,
        written_name: &str,
        candidates: &[StdlibCandidate<'_>],
    ) -> Option<ImportedIntrinsic> {
        let source = self.db.lookup_file(self.fim.file)?;
        let tree = item_tree(self.db, source);
        let mut named: Option<(usize, SmolStr)> = None;
        let mut has_rival = false;
        // An import that renames a declaration takes away the name that star
        // and default imports give it.
        let mut renamed: u8 = 0;
        let mut star_imported: u8 = 0;
        for import in &tree.imports {
            match import {
                ImportItem::Named { path, alias } => {
                    let Some((name, package)) = path.split_last() else {
                        continue;
                    };
                    let found = candidates.iter().position(|candidate| {
                        package_segments_match(package, candidate.package)
                            && candidate.names.contains(&name.as_str())
                    });
                    if alias.as_ref().unwrap_or(name).as_str() == written_name {
                        match found {
                            Some(index) => named = Some((index, SmolStr::new(name.as_str()))),
                            None => has_rival = true,
                        }
                    } else if let Some(index) = found
                        && name.as_str() == written_name
                    {
                        renamed |= 1 << index;
                    }
                }
                ImportItem::Star { path } => {
                    for (index, candidate) in candidates.iter().enumerate() {
                        if package_segments_match(path, candidate.package) {
                            star_imported |= 1 << index;
                        }
                    }
                }
                _ => {}
            }
        }
        let is_named = named.is_some();
        let (index, declared_name) = named.or_else(|| {
            let index = candidates
                .iter()
                .enumerate()
                .position(|(index, candidate)| {
                    candidate.names.contains(&written_name)
                        && renamed & (1 << index) == 0
                        && (candidate.default_imported
                            || star_imported & (1 << index) != 0
                            || self.is_own_package(candidate.package))
                })?;
            Some((index, SmolStr::new(written_name)))
        })?;
        Some(ImportedIntrinsic {
            index,
            declared_name,
            is_named,
            has_rival,
        })
    }

    fn is_own_package(&self, package: &[&str]) -> bool {
        self.fim
            .package
            .as_ref()
            .is_some_and(|own| package_segments_match(own.segments(), package))
    }

    /// Whether a declaration outside `package` takes `call` before the
    /// intrinsic `found` does.
    fn is_hidden(
        &self,
        at: ExprId<'db>,
        written_name: &str,
        found: &ImportedIntrinsic,
        package: &[&str],
        call: &IntrinsicCall<'_, 'db>,
    ) -> bool {
        // What an import that resolves to nothing would take is unknown. The
        // class of `package` with the name is not what the import means.
        let names_class = || {
            self.class_of_name(written_name).is_some_and(|class| {
                let name = class.fqn(self.db);
                !package_matches(name.package.as_str(), package)
                    || !matches!(&name.class_path[..], [only] if only == written_name)
            })
        };
        if found.has_rival
            && !found.is_named
            && self
                .written_extensions(at, written_name, &|_| true)
                .is_empty()
            && !names_class()
        {
            return true;
        }
        self.written_extensions(at, written_name, &|candidate| {
            !(found.is_named && self.is_of_own_package(candidate))
                && self.takes_call(candidate, call)
        })
        .iter()
        .any(|resolved| !self.is_in_package(resolved, package))
    }

    /// The functions and properties `name`, extensions or not, that `accepts`
    /// takes in the scopes of the file around `at`.
    pub(super) fn written_extensions(
        &self,
        at: ExprId<'db>,
        name: &str,
        accepts: &dyn Fn(&ResolvedName<'db>) -> bool,
    ) -> Names<'db> {
        let site = self.use_site(at);
        let facts = &crate::WrittenFacts;
        let mut found =
            crate::resolve_extension_in_written_scopes(self.db, &site, name, facts, accepts);
        found.extend(crate::resolve_extension_property_in_written_scopes(
            self.db,
            &site,
            name,
            KotlinApiUseSite::Read,
            facts,
            accepts,
        ));
        found
    }

    /// Whether `resolved` is a top-level declaration of the file's package.
    fn is_of_own_package(&self, resolved: &ResolvedName<'db>) -> bool {
        let is_top_level = match resolved {
            ResolvedName::TopLevelFn { .. } => true,
            ResolvedName::Member { owner, .. } => {
                vlie_declaration_index::type_decl_from(self.db, self.fim.file, *owner)
                    .is_kotlin_file_facade(self.db)
            }
            _ => false,
        };
        let own: Vec<&str> = self
            .fim
            .package
            .iter()
            .flat_map(|package| package.segments())
            .map(|segment| segment.as_str())
            .collect();
        is_top_level && self.is_in_package(resolved, &own)
    }

    fn is_in_package(&self, resolved: &ResolvedName<'db>, expected_pkg: &[&str]) -> bool {
        match resolved {
            ResolvedName::TopLevelFn { file, .. } => self.db.lookup_file(*file).is_some_and(|sf| {
                item_tree(self.db, sf)
                    .package
                    .as_ref()
                    .map_or(expected_pkg.is_empty(), |pkg| {
                        package_segments_match(pkg.segments(), expected_pkg)
                    })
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
        // A field `name` of a Java enum goes before `kotlin.Enum.name` where
        // it can be read from a value, and it is no constant.
        let hides_name = crate::members_over_type_closure(self.db, owner, "name", self.fim.file)
            .iter()
            .any(|found| {
                matches!(
                    found,
                    ResolvedName::Member { owner: declaring, member_index }
                        if *declaring == owner
                            && members.iter().any(|m| {
                                m.member_index == *member_index
                                    && !m.modifiers.contains(Modifiers::STATIC)
                                    && matches!(
                                        m.kind,
                                        MemberDeclKind::Field { .. }
                                            | MemberDeclKind::Property { .. }
                                    )
                            })
                )
            });
        if hides_name {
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
        let value = |name: SmolStr| NamedIntrinsic::Value(Constant::String(name.into()));
        if let Some(ty) = type_ref {
            let tid = self.class_named(ty)?;
            return self.callable_on_type(at, tid, method_name).map(value);
        }
        if let Some(bound) = bound {
            let tid = match &self.bwsm.body.exprs[bound] {
                Expr::This { qualifier: None } => Some(self.enclosing_object()?),
                _ => self.resolve_type_path(bound),
            };
            return match tid {
                Some(tid) => self.callable_on_type(at, tid, method_name).map(value),
                None => Some(NamedIntrinsic::BoundRef {
                    bound,
                    method_ref: at,
                }),
            };
        }
        let segments = [method_name.clone()];
        let names = self.resolve_segments_all(at, &segments)?;
        let [single] = names.as_slice() else {
            return None;
        };
        match single {
            ResolvedName::Type(_) => Some(value("<init>".into())),
            _ => self.declared_name(single).map(value),
        }
    }

    /// The object `this` is in the body, when it is one.
    fn enclosing_object(&self) -> Option<TypeId<'db>> {
        let innermost = *crate::enclosing_type_ids(self.db, self.func).first()?;
        let decl = vlie_declaration_index::type_decl_from(self.db, self.fim.file, innermost);
        matches!(
            decl.kind(self.db),
            DeclKind::Object | DeclKind::CompanionObject
        )
        .then_some(innermost)
    }

    /// The name a callable is declared with, whatever an import calls it.
    fn declared_name(&self, callable: &ResolvedName<'db>) -> Option<SmolStr> {
        match *callable {
            ResolvedName::TopLevelFn { file, item_index }
            | ResolvedName::ScriptProperty { file, item_index } => {
                let tree = item_tree(self.db, self.db.lookup_file(file)?);
                match tree.items.get(item_index as usize)? {
                    Item::Function(item) => Some(SmolStr::new(item.name.as_str())),
                    Item::Property(item) => Some(SmolStr::new(item.name.as_str())),
                    _ => None,
                }
            }
            ResolvedName::Member {
                owner,
                member_index,
            }
            | ResolvedName::Extension {
                receiver: owner,
                member_index,
            } => vlie_declaration_index::type_decl_from(self.db, self.fim.file, owner)
                .member(self.db, member_index)
                .map(|member| SmolStr::new(member.name.as_str())),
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
        self.callable_on_type(method_ref, tid, method_name)
            .map(|name| Constant::String(name.into()))
    }

    /// The declared name of the one callable a reference `owner::name` means:
    /// a member, else one of the companion object, else an extension.
    fn callable_on_type(&self, at: ExprId<'db>, owner: TypeId<'db>, name: &str) -> Option<SmolStr> {
        let members = self.accessible_members(owner, name);
        let members = if members.is_empty() {
            vlie_declaration_index::companion_type_id(self.db, owner)
                .map(|companion| self.accessible_members(companion, name))
                .unwrap_or_default()
        } else {
            members
        };
        let found = if members.is_empty() {
            self.extensions_of(at, owner, name)
        } else {
            members
        };
        match found.as_slice() {
            [single] => self.declared_name(single),
            _ => None,
        }
    }

    /// The members `name` of `owner` that this body has access to. Kotlin
    /// keeps a `private` member to the class that declares it.
    fn accessible_members(&self, owner: TypeId<'db>, name: &str) -> Names<'db> {
        let mut members = crate::members_over_type_closure(self.db, owner, name, self.fim.file);
        members.retain(|member| {
            let ResolvedName::Member {
                owner,
                member_index,
            } = member
            else {
                return true;
            };
            vlie_declaration_index::type_decl_from(self.db, self.fim.file, *owner)
                .member(self.db, *member_index)
                .is_none_or(|member| member.visibility != Visibility::Private)
                || crate::enclosing_type_ids(self.db, self.func).contains(owner)
        });
        members
    }

    /// The functions and properties `name` that extend `class`.
    fn extensions_of(&self, at: ExprId<'db>, class: TypeId<'db>, name: &str) -> Names<'db> {
        let site = self.use_site(at);
        let accepts = |candidate: &ResolvedName<'db>| self.extends_class(candidate, class);
        let mut found =
            crate::resolve_extension_in_body(self.db, &site, name, &crate::WrittenFacts, &accepts);
        found.extend(crate::resolve_extension_property_in_body_for_use(
            self.db,
            &site,
            name,
            KotlinApiUseSite::Reference,
            &crate::WrittenFacts,
            &accepts,
        ));
        found
    }

    fn class_of_name(&self, name: &str) -> Option<TypeId<'db>> {
        self.class_named(&TypeRef::named(Vec::new(), vlie_item_tree::Name::new(name)))
    }

    fn class_named(&self, ty: &TypeRef) -> Option<TypeId<'db>> {
        class_in_scope(self.db, self.fim, self.func, ty)
    }

    /// The top-level property a name qualified with its package means. A
    /// `private` one is its file's own.
    pub(super) fn package_property(
        &self,
        at: ExprId<'db>,
        segments: &[SmolStr],
    ) -> Option<ResolvedName<'db>> {
        let (name, package) = segments.split_last()?;
        if !(1..=package.len()).all(|end| self.can_be_package(at, &package[..end])) {
            return None;
        }
        let package = package.join(".");
        let from = self.fim.file;
        let view = vlie_declaration_index::ClassViewKey::of_file(self.db, from);
        let source = vlie_declaration_index::source_package_members(self.db, from, &package, name)
            .into_iter()
            .filter(|member| !member.is_function)
            .map(|member| (member.facade, member.item_index));
        let library =
            vlie_declaration_index::classpath_package_members(self.db, view, &package, name);
        source
            .chain(library)
            .find(|&(owner, member_index)| {
                owner.origin(self.db) == DeclOrigin::Source(from)
                    || vlie_declaration_index::type_decl_from(self.db, from, owner)
                        .member(self.db, member_index)
                        .is_some_and(|member| member.visibility != Visibility::Private)
            })
            .map(|(owner, member_index)| ResolvedName::Member {
                owner,
                member_index,
            })
    }

    fn resolve_type_path(&self, expr: ExprId<'db>) -> Option<TypeId<'db>> {
        let (at, segments) = self.collect_path(expr)?;
        match self.resolve_segments(at, &segments)? {
            ResolvedName::Type(tid) => Some(tid),
            _ => None,
        }
    }

    pub(super) fn builtin_type_id(&self, value: &Constant) -> Option<TypeId<'db>> {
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

    pub(super) fn use_site(&self, at: ExprId<'db>) -> crate::UseSite<'a, 'db> {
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
    ) -> Option<Names<'db>> {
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
