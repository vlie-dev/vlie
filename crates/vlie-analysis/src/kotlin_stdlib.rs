// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The Kotlin standard-library function table.
//!
//! A check that recognizes a standard-library call matches the call's
//! *resolved callee*, never its spelling, so a user's own `first` or `let`
//! does not match. [`lookup`] maps a callee, named by its fully qualified
//! name, receiver and parameter shape, to the [`StdlibFn`] entry that holds
//! the facts checks share:
//!
//! - a stable [`id`](StdlibFn::id) checks name the call by;
//! - the Kotlin API version the function [`since`](StdlibFn::since) exists,
//!   so a check offers a replacement only when [`StdlibFn::offered_at`] says
//!   the module's API version has it;
//! - the [`Facts`] about the call: pure, returns its receiver, inline with a
//!   lambda called in place, result must be used.
//!
//! The table is static data. Every check that needs stdlib facts extends it
//! instead of keeping its own list of names and versions.
//!
//! The API version of a module is [`api_version`]: the `-api-version` of its
//! compilation's kotlinc invocation, else the module's Kotlin language
//! version, which is kotlinc's own default.

use std::sync::OnceLock;

use rustc_hash::FxHashMap;
use smol_str::SmolStr;
use vlie_common::FileId;
use vlie_common::KotlinVersion;
use vlie_hir::{DefId, DefKind};
use vlie_salsa::Db;
use vlie_stubs::kotlin_model::{
    KotlinClassifier, KotlinConstructor, KotlinFunction, KotlinMemberInfo, KotlinProperty,
    KotlinType, KotlinTypeParameter, KotlinValueParameter,
};

/// What kind of declaration an entry or a callee is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CalleeKind {
    /// A function, member or extension.
    Function,
    /// A property, member or extension; the callee is its getter.
    Property,
    /// A constructor; the entry's name is the class's fully qualified name.
    Constructor,
}

/// The facts about a call that checks share.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Facts {
    /// The call has no side effect and depends only on its arguments.
    pub pure: bool,
    /// The call returns its receiver.
    pub returns_receiver: bool,
    /// The call is `inline` and calls its lambda argument in place.
    pub calls_in_place: bool,
    /// Discarding the call's result is a mistake.
    pub must_use: bool,
}

impl Facts {
    const NONE: Facts = Facts {
        pure: false,
        returns_receiver: false,
        calls_in_place: false,
        must_use: false,
    };
    const PURE: Facts = Facts {
        pure: true,
        must_use: true,
        ..Facts::NONE
    };
    /// An inline function that calls its lambda in place and returns its
    /// result.
    const SCOPE: Facts = Facts {
        calls_in_place: true,
        ..Facts::NONE
    };
    /// A pure function that calls its lambda in place.
    const PURE_INLINE: Facts = Facts {
        calls_in_place: true,
        ..Facts::PURE
    };
    const RETURNS_RECEIVER: Facts = Facts {
        returns_receiver: true,
        calls_in_place: true,
        ..Facts::NONE
    };
}

/// One standard-library declaration a check recognizes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StdlibFn {
    /// The identifier checks use: `Iterable.first`, `CharSequence.substring`.
    /// An overload that differs only in its parameters appends them:
    /// `Iterable.first(Function1)`.
    pub id: &'static str,
    /// What the declaration is.
    pub kind: CalleeKind,
    /// The fully qualified name: the package for a top-level declaration,
    /// the class for a member, followed by the declaration's name.
    pub name: &'static str,
    /// The fully qualified class of the extension receiver, where a type
    /// parameter stands for its first upper bound (`kotlin.Any` when it has
    /// none).
    pub receiver: Option<&'static str>,
    /// The fully qualified classes of the value parameters, in order, under
    /// the same rule as `receiver`. A function-typed parameter is
    /// `kotlin.FunctionN`.
    pub params: &'static [&'static str],
    /// The first Kotlin API version that has the declaration, as its
    /// `@SinceKotlin` says (1.0 without one).
    pub since: KotlinVersion,
    /// The facts checks share.
    pub facts: Facts,
}

impl StdlibFn {
    /// Whether a module compiled against `api_version` has this declaration,
    /// so a check may suggest it as a replacement.
    pub fn offered_at(&self, api_version: KotlinVersion) -> bool {
        api_version >= self.since
    }

    fn matches(&self, callee: &StdlibCallee) -> bool {
        self.kind == callee.kind
            && self.name == callee.name
            && self.receiver == callee.receiver.as_deref()
            && self.params.len() == callee.params.len()
            && self
                .params
                .iter()
                .zip(&callee.params)
                .all(|(entry, param)| *entry == param.as_str())
    }
}

/// A resolved callee, described the way the table keys it.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct StdlibCallee {
    /// What the callee is.
    pub kind: CalleeKind,
    /// Its fully qualified name, as [`StdlibFn::name`].
    pub name: SmolStr,
    /// Its extension receiver's class, as [`StdlibFn::receiver`].
    pub receiver: Option<SmolStr>,
    /// Its value parameters' classes, as [`StdlibFn::params`].
    pub params: Vec<SmolStr>,
}

impl StdlibCallee {
    /// The callee a Kotlin function declaration describes. `container` is
    /// the package of a top-level function or the fully qualified class of a
    /// member.
    pub fn of_function(container: &str, function: &KotlinFunction) -> Self {
        Self {
            kind: CalleeKind::Function,
            name: qualified(container, &function.name),
            receiver: function
                .receiver
                .as_ref()
                .map(|ty| class_of(ty, &[&function.type_parameters])),
            params: params_of(&function.value_parameters, &[&function.type_parameters]),
        }
    }

    /// The callee a Kotlin property declaration describes.
    pub fn of_property(container: &str, property: &KotlinProperty) -> Self {
        Self {
            kind: CalleeKind::Property,
            name: qualified(container, &property.name),
            receiver: property
                .receiver
                .as_ref()
                .map(|ty| class_of(ty, &[&property.type_parameters])),
            params: Vec::new(),
        }
    }

    /// The callee a constructor of `class` describes. A parameter typed by one
    /// of the class's type parameters is `kotlin.Any`: the table keys no
    /// constructor of a class whose type parameters have bounds.
    pub fn of_constructor(class: &str, constructor: &KotlinConstructor) -> Self {
        Self {
            kind: CalleeKind::Constructor,
            name: SmolStr::new(class),
            receiver: None,
            params: params_of(&constructor.value_parameters, &[]),
        }
    }
}

fn qualified(container: &str, name: &str) -> SmolStr {
    if container.is_empty() {
        SmolStr::new(name)
    } else {
        SmolStr::from(format!("{container}.{name}"))
    }
}

fn params_of(params: &[KotlinValueParameter], scope: &[&[KotlinTypeParameter]]) -> Vec<SmolStr> {
    params
        .iter()
        .map(|param| class_of(&param.ty, scope))
        .collect()
}

/// The fully qualified class `ty` stands for, with a type parameter standing
/// for its first upper bound.
fn class_of<'a>(mut ty: &'a KotlinType, scope: &[&'a [KotlinTypeParameter]]) -> SmolStr {
    const ANY: &str = "kotlin.Any";
    let mut seen: Vec<u32> = Vec::new();
    loop {
        match &ty.classifier {
            KotlinClassifier::Class(name) | KotlinClassifier::TypeAlias(name) => {
                return SmolStr::new(name.replace(['/', '$'], "."));
            }
            KotlinClassifier::TypeParameter { id, .. } => {
                if seen.contains(id) {
                    return SmolStr::new(ANY);
                }
                seen.push(*id);
                let Some(bound) = scope
                    .iter()
                    .flat_map(|params| params.iter())
                    .find(|param| param.id == *id)
                    .and_then(|param| param.upper_bounds.first())
                else {
                    return SmolStr::new(ANY);
                };
                ty = bound;
            }
            KotlinClassifier::Unresolved => return SmolStr::new(ANY),
        }
    }
}

/// The callee `def` resolves to, when it is a Kotlin library declaration
/// whose metadata the class file carries.
///
/// A declaration from source, or a Java one, has no standard-library
/// metadata and so is no entry of the table, whatever it is named.
pub fn callee_of<'db>(db: &'db dyn Db, def: DefId<'db>) -> Option<StdlibCallee> {
    let (DefKind::Function(member) | DefKind::Property(member) | DefKind::Constructor(member)) =
        def.kind
    else {
        return None;
    };
    let decl = vlie_def::type_decl(db, member.owner);
    let info = decl.kotlin_member(member.index)?;
    let fqn = member.owner.fqn(db);
    let class = if fqn.class_path.is_empty() {
        fqn.package.to_string()
    } else if fqn.package.is_empty() {
        fqn.class_path.join(".")
    } else {
        format!("{}.{}", fqn.package, fqn.class_path.join("."))
    };
    let container = if decl.is_kotlin_file_facade(db) {
        fqn.package.as_str()
    } else {
        class.as_str()
    };
    match info {
        KotlinMemberInfo::Function(function) => {
            Some(StdlibCallee::of_function(container, function))
        }
        KotlinMemberInfo::Property(property) => {
            Some(StdlibCallee::of_property(container, property))
        }
        KotlinMemberInfo::Constructor(constructor) => {
            Some(StdlibCallee::of_constructor(&class, constructor))
        }
        _ => None,
    }
}

/// The Kotlin API version the module of `file` compiles against: the
/// `-api-version` of its compilation's kotlinc invocation, else its Kotlin
/// language version. Pass it to [`StdlibFn::offered_at`].
pub fn api_version(db: &dyn Db, file: FileId) -> KotlinVersion {
    vlie_salsa::kotlinc_options_of(db, file)
        .and_then(|options| options.api_version)
        .unwrap_or_else(|| vlie_salsa::resolve_target_versions(db, file).kotlin)
}

/// The entry for `callee`, when the standard library declares it and a check
/// recognizes it.
pub fn lookup(callee: &StdlibCallee) -> Option<&'static StdlibFn> {
    index()
        .get(callee.name.as_str())?
        .iter()
        .copied()
        .find(|entry| entry.matches(callee))
}

/// Every entry, in the order the table lists them.
pub fn entries() -> &'static [StdlibFn] {
    table::TABLE
}

fn index() -> &'static FxHashMap<&'static str, Vec<&'static StdlibFn>> {
    static INDEX: OnceLock<FxHashMap<&'static str, Vec<&'static StdlibFn>>> = OnceLock::new();
    INDEX.get_or_init(|| {
        let mut index: FxHashMap<&'static str, Vec<&'static StdlibFn>> = FxHashMap::default();
        for entry in table::TABLE {
            index.entry(entry.name).or_default().push(entry);
        }
        index
    })
}

mod table;

#[cfg(test)]
mod tests;
