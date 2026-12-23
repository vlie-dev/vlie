// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Core name resolution types.
//!
//! These types are produced by resolution passes and consumed by type inference.

use smallvec::SmallVec;
use smol_str::SmolStr;
use vlie_common::FileId;
use vlie_def::PackageName;
use vlie_hir::BindingId;
use vlie_salsa::TypeId;

/// The result of resolving a single name to its declaration.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ResolvedName<'db> {
    /// A locally-bound variable or parameter.
    Local(BindingId<'db>),
    /// A local of `owner`, the method that creates the anonymous class whose
    /// method names it: a capture (JLS 15.9.5), its binding belonging to
    /// `owner`'s body rather than to the one being resolved.
    Captured {
        owner: vlie_hir::FunctionLoc<'db>,
        binding: BindingId<'db>,
    },
    /// A type declaration (class, interface, enum, object, …).
    Type(TypeId<'db>),
    /// A member (method, field, property, enum constant) of a known owner type.
    Member {
        owner: TypeId<'db>,
        member_index: u32,
    },
    /// A package prefix (not a terminal resolution — needs further segments).
    Package(PackageName),
    /// A Kotlin extension member whose receiver type is known.
    Extension {
        receiver: TypeId<'db>,
        member_index: u32,
    },
    /// A Kotlin top-level function (`Item::Function`) declared in a source file,
    /// identified by the file and its index among that file's top-level items.
    /// Top-level functions are not members of any class, so they need their own
    /// resolution — the workspace type index only holds `Item::Class`.
    TopLevelFn { file: FileId, item_index: u32 },
    /// Property declared by the script itself, which has no file facade.
    ScriptProperty { file: FileId, item_index: u32 },
    /// Resolution failed — name not found, ambiguous, or visibility violation.
    /// Diagnostics are emitted separately; this variant lets callers pattern-match
    /// without unwrapping an `Option`.
    Error,
}

/// The namespace dimension of a name lookup.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Namespace {
    /// Class, interface, enum, annotation type, object, type alias.
    Type,
    /// Variable, property, method, function, enum constant.
    Value,
    /// Both type and value namespaces (used for Kotlin objects which occupy both).
    Both,
}

/// The outcome of resolving a (possibly qualified) path.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PathResolution<'db> {
    /// The full path resolved to at least one candidate.
    Resolved(SmallVec<[ResolvedName<'db>; 1]>),
    /// The first segment(s) resolved, but type inference must handle the rest.
    NeedsInference {
        resolved_prefix: ResolvedName<'db>,
        remaining: Box<[SmolStr]>,
    },
    /// No candidate found anywhere in scope.
    Unresolved,
}

/// The outcome of resolving a single explicit import to a declaration.
#[derive(Clone, PartialEq, Eq, salsa::SalsaValue)]
pub enum ImportTarget<'db> {
    /// Resolved to a type (class, interface, enum, …).
    Type(TypeId<'db>),
    /// Resolved to a static member of a type.
    Member {
        owner: TypeId<'db>,
        member_index: u32,
    },
    /// Resolved to a Kotlin typealias, which stands for another type.
    TypeAlias(vlie_def::TypeAliasLoc<'db>),
    /// The import path could not be resolved (diagnostic already emitted).
    Unresolved,
}

impl<'db> std::fmt::Debug for ImportTarget<'db> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ImportTarget::Type(_) => write!(f, "ImportTarget::Type(...)"),
            ImportTarget::Member { member_index, .. } => {
                write!(f, "ImportTarget::Member {{ member_index: {member_index} }}")
            }
            ImportTarget::TypeAlias(_) => write!(f, "ImportTarget::TypeAlias(...)"),
            ImportTarget::Unresolved => write!(f, "ImportTarget::Unresolved"),
        }
    }
}

/// A star import (`import foo.bar.*` or `import static foo.bar.Baz.*`).
#[derive(Clone, PartialEq, Eq, salsa::SalsaValue)]
pub struct StarImport<'db> {
    /// The source to scan when resolving a name against this star import.
    pub source: StarImportSource<'db>,
}

/// Discriminates the two kinds of star import sources.
#[derive(Clone, PartialEq, Eq, salsa::SalsaValue)]
pub enum StarImportSource<'db> {
    /// `import foo.bar.*` — scan all types in the named package.
    Package(PackageName),
    /// `import foo.bar.Baz.*` — scan the member types the named type
    /// declares (JLS 7.5.2), and in Kotlin the static members of a Java
    /// class too.
    Type(TypeId<'db>),
    /// `import static foo.bar.Baz.*` — scan the static members the named
    /// type declares or inherits, member types among them (JLS 7.5.4).
    Static(TypeId<'db>),
}

/// A candidate from `visible_names_at` — a name visible at a given scope position.
///
/// `PartialEq` is derived because Salsa backdates on it: `visible_names_in_scope`
/// is memoized, and an equality that missed a change would suppress
/// invalidation of everything downstream. Structural by construction — see the
/// guard in `crates/vlie-salsa/tests/it/partial_eq_guard.rs`.
#[derive(Clone, Debug, PartialEq)]
pub struct CompletionCandidate<'db> {
    /// The name as it appears in source.
    pub name: SmolStr,
    /// What this name refers to.
    pub kind: CompletionCandidateKind<'db>,
}

/// Discriminates what a `CompletionCandidate` resolves to.
#[derive(Clone, Debug, PartialEq)]
pub enum CompletionCandidateKind<'db> {
    /// A locally-bound variable or parameter.
    Local(BindingId<'db>),
    /// A local variable or parameter of the body `owner`, which declares the
    /// local or anonymous class whose member's body sees it (JLS 15.9.5,
    /// 6.3), as [`ResolvedName::Captured`] names one.
    Captured {
        owner: vlie_hir::FunctionLoc<'db>,
        binding: BindingId<'db>,
    },
    /// A top-level function or script property in the file's item tree.
    TopLevel { file: FileId, item_index: u32 },
    /// A member (method, field, property) of a known owner type.
    Member {
        owner: TypeId<'db>,
        member_index: u32,
    },
    /// A type declaration (class, interface, enum, object, …).
    Type(TypeId<'db>),
    /// A package prefix.
    Package(PackageName),
    /// A Kotlin extension member whose receiver type is known.
    Extension {
        receiver: TypeId<'db>,
        member_index: u32,
    },
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn namespace_eq() {
        assert_eq!(Namespace::Type, Namespace::Type);
        assert_ne!(Namespace::Type, Namespace::Value);
    }

    #[test]
    fn import_target_debug_unresolved() {
        let t: ImportTarget<'_> = ImportTarget::Unresolved;
        assert!(format!("{t:?}").contains("Unresolved"));
    }
}
