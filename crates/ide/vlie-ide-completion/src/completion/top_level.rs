// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The top-level Kotlin functions, properties and typealiases a plain name
//! can mean, from the callable index, with the import each one needs.
//!
//! The index names far more declarations than a list holds, and reading a
//! signature decodes a class file, so a candidate starts with its name alone
//! and gets the rest only when the ranking keeps it ([`Pending::resolve`]).

use rustc_hash::{FxHashMap, FxHashSet};
use smol_str::SmolStr;
use vlie_hir_queries::MemberId;
use vlie_inference_bodies::ExtensionKind;
use vlie_type_model::Type;

use crate::callables::{
    CallableLookup, CallableTarget, KotlinCallable, kotlin_callables, kotlin_top_levels,
};
use crate::cursor_scope::CursorScope;
use crate::importable::{cancellable, qualified};
use crate::navigation::{file_package, view_of};

use super::imports::Imports;
use super::items::{member_item, simple_item};
use super::ranking::Locality;
use super::{CompletionItem, CompletionKind, Site};

/// What tells the item of one candidate from every other: its label, its kind
/// and the qualified name it starts with as detail.
type Key = (SmolStr, CompletionKind, Option<String>);

/// The declarations behind one item, the overloads of a function.
struct Declarations<'db> {
    name: SmolStr,
    package: SmolStr,
    /// Each declaration, an extension with the receiver it is offered on.
    targets: Vec<(CallableTarget<'db>, Option<Type<'db>>)>,
}

/// The candidates whose declarations are still unread.
#[derive(Default)]
pub(super) struct Pending<'db> {
    found: FxHashMap<Key, Declarations<'db>>,
}

/// Where a declaration stands for the completing file.
struct Scope {
    package: SmolStr,
    imports: Imports,
    implicit: &'static [&'static str],
}

/// How an item refers to its declaration.
struct Reference {
    group: Locality,
    score: i32,
    import: Option<SmolStr>,
    insert: Option<String>,
}

impl Reference {
    /// By its simple name alone.
    fn near(score: i32) -> Self {
        Reference {
            group: Locality::Near,
            score,
            import: None,
            insert: None,
        }
    }
}

impl Scope {
    fn of(site: &Site<'_>) -> Self {
        let db = site.access.db;
        let file = site.access.file;
        Scope {
            package: file_package(db, file),
            imports: Imports::of(db, file),
            implicit: vlie_salsa::target_platform_of(db, file.file_id(db)).kotlin_imports(),
        }
    }

    /// How the file refers to `name` of `package`, or `None` when it can't.
    fn reference(&self, package: &str, name: &str, fqn: &str, member: bool) -> Option<Reference> {
        if !self.imports.clashes(name, fqn) {
            if package == self.package {
                return Some(Reference::near(20));
            }
            if self.imports.names(fqn) || self.implicit.contains(&package) {
                return Some(Reference::near(30));
            }
        }
        let (score, import, insert) = self.imports.offer(package, name, fqn)?;
        // An extension can't be written by its qualified name.
        if member && insert.is_some() {
            return None;
        }
        Some(Reference {
            group: Locality::Remote,
            score,
            import,
            insert,
        })
    }
}

/// Which declarations [`candidates`] offers.
#[derive(Copy, Clone)]
pub(super) enum Wanted<'a, 'db> {
    /// The typealiases, where only a type can go.
    TypeAliases,
    /// What the package `name` declares, written after it, so with nothing to
    /// import: its typealiases, and unless only `types` fit, its functions
    /// and properties.
    Package { name: &'a str, types: bool },
    /// Functions, properties and typealiases, and the extensions that the
    /// implicit receivers of `lambdas` take.
    Names {
        lambdas: &'a [Type<'db>],
        schema_names: &'a FxHashSet<SmolStr>,
    },
}

/// The items of the top-level declarations whose name `keep` accepts.
pub(super) fn candidates<'db>(
    site: &Site<'db>,
    wanted: Wanted<'_, 'db>,
    keep: &dyn Fn(&str) -> bool,
) -> (Vec<CompletionItem>, Pending<'db>) {
    let db = site.access.db;
    let file = site.access.file;
    let scope = Scope::of(site);
    let mut out = Vec::new();
    let mut pending = Pending::default();
    let mut add = |label: &SmolStr,
                   found: KotlinCallable<'db>,
                   receiver: Option<Type<'db>>,
                   reference: Reference| {
        let kind = match found.target {
            CallableTarget::Function(_) => CompletionKind::Function,
            CallableTarget::Property(_) => CompletionKind::Property,
            CallableTarget::TypeAlias(_) => CompletionKind::TypeAlias,
        };
        if let Wanted::Names { schema_names, .. } = wanted
            && kind == CompletionKind::Property
            && schema_names.contains(label)
        {
            return;
        }
        let fqn = qualified(&found.package, &found.name);
        let key = (label.clone(), kind, Some(fqn.to_string()));
        if !matches!(found.target, CallableTarget::TypeAlias(_)) {
            if let Some(declarations) = pending.found.get_mut(&key) {
                // Which receiver takes an extension is told only later, so
                // each one in force stays.
                let alternative = (found.target, receiver);
                if !declarations.targets.contains(&alternative) {
                    declarations.targets.push(alternative);
                }
                return;
            }
            pending.found.insert(
                key,
                Declarations {
                    name: found.name,
                    package: found.package,
                    targets: vec![(found.target, receiver)],
                },
            );
        }
        let item = CompletionItem {
            detail: Some(fqn.to_string()),
            import: reference.import,
            insert: reference.insert,
            score: reference.score,
            ..simple_item(label.to_string(), kind)
        };
        // Only where every kind of name goes do the groups keep apart.
        out.push(match wanted {
            Wanted::Names { .. } => reference.group.place(item),
            Wanted::TypeAliases | Wanted::Package { .. } => item,
        });
    };

    let wanted_kind = |target: &CallableTarget<'db>| match wanted {
        Wanted::TypeAliases | Wanted::Package { types: true, .. } => {
            matches!(target, CallableTarget::TypeAlias(_))
        }
        Wanted::Names { .. } | Wanted::Package { types: false, .. } => true,
    };
    // The walk asks it of each declaration of the workspace and the classpath.
    let keep = &|name: &str| {
        db.unwind_if_revision_cancelled();
        keep(name)
    };
    let top_levels = cancellable(db, kotlin_top_levels(db, file, keep).into_iter())
        .filter(|found| wanted_kind(&found.target));
    if let Wanted::Package { name, .. } = wanted {
        for found in top_levels.filter(|found| found.package == name) {
            add(&found.name.clone(), found, None, Reference::near(0));
        }
        return (out, pending);
    }
    let aliased = |fqn: &str| scope.imports.alias(fqn).is_some();
    for found in top_levels {
        let fqn = qualified(&found.package, &found.name);
        if !aliased(&fqn)
            && let Some(reference) = scope.reference(&found.package, &found.name, &fqn, false)
        {
            add(&found.name.clone(), found, None, reference);
        }
    }
    // A declaration imported under another name goes by that name.
    for (path, alias) in &scope.imports.aliases {
        if !keep(alias) {
            continue;
        }
        let (package, name) = path.rsplit_once('.').unwrap_or(("", path));
        for found in kotlin_callables(db, file, CallableLookup::Name(name)) {
            // An extension needs a receiver, which the walk below gives it.
            if found.package == package && !found.is_extension && wanted_kind(&found.target) {
                add(alias, found, None, Reference::near(30));
            }
        }
    }
    if let Wanted::Names { lambdas, .. } = wanted {
        for &receiver in lambdas {
            let extensions = kotlin_callables(db, file, CallableLookup::Receiver(receiver));
            for found in cancellable(db, extensions.into_iter()) {
                let fqn = qualified(&found.package, &found.name);
                // It is called like a member of the receiver.
                let member = || Reference {
                    group: Locality::Member,
                    score: 35,
                    import: None,
                    insert: None,
                };
                if aliased(&fqn) {
                    for (path, alias) in &scope.imports.aliases {
                        if *path == *fqn && keep(alias) {
                            add(alias, found.clone(), Some(receiver), member());
                        }
                    }
                    continue;
                }
                if !keep(&found.name) {
                    continue;
                }
                let Some(reference) = scope.reference(&found.package, &found.name, &fqn, true)
                else {
                    continue;
                };
                let reference = if reference.import.is_none() {
                    member()
                } else {
                    reference
                };
                add(&found.name.clone(), found, Some(receiver), reference);
            }
        }
    }
    (out, pending)
}

impl<'db> Pending<'db> {
    /// `item` with what its declarations say: the signature, the snippet and
    /// the location. `None` when every declaration behind it is an extension
    /// its receiver doesn't take. An item of no pending candidate is returned
    /// as it is.
    pub(super) fn resolve(
        &self,
        site: &Site<'db>,
        cursor: Option<&CursorScope<'db>>,
        mut item: CompletionItem,
    ) -> Option<CompletionItem> {
        let key = (item.label.clone(), item.kind, item.detail.clone());
        let Some(declarations) = self.found.get(&key) else {
            return Some(item);
        };
        let db = site.access.db;
        let mut applicable: Vec<MemberId<'db>> = Vec::new();
        for &(target, receiver) in &declarations.targets {
            let (member, kind) = match target {
                CallableTarget::Function(member) => (member, ExtensionKind::Function),
                CallableTarget::Property(member) => (member, ExtensionKind::Property),
                CallableTarget::TypeAlias(_) => continue,
            };
            if !applicable.contains(&member)
                && receiver.is_none_or(|receiver| takes(site, cursor, receiver, (member, kind)))
            {
                applicable.push(member);
            }
        }
        let first = *applicable.first()?;
        let more = applicable.len() - 1;
        let view = view_of(db, site.access.file);
        let Some(declared) = member_item(db, view, first, true) else {
            return Some(item);
        };
        if let Some(signature) = declared.detail {
            let overloads = match more {
                0 => String::new(),
                n => format!(" (+{n} overloads)"),
            };
            let package = &declarations.package;
            item.detail = Some(if package.is_empty() {
                format!("{signature}{overloads}")
            } else {
                format!("{signature}{overloads} ({package})")
            });
        }
        // The snippet writes what accepting inserts, the qualified name where
        // an import would clash.
        let written = item.insert.as_deref().unwrap_or(&item.label);
        item.snippet = declared.snippet.map(|snippet| {
            if more > 0 {
                return format!("{written}($0)");
            }
            match snippet.strip_prefix(declarations.name.as_str()) {
                Some(arguments) => format!("{written}{arguments}"),
                None => snippet,
            }
        });
        item.target = declared.target;
        item.symbol = declared.symbol;
        item.deprecated = declared.deprecated;
        Some(item)
    }
}

/// Whether `extension` takes a value of type `receiver`, as member
/// completion decides it. With no body to check it from, it is offered.
fn takes<'db>(
    site: &Site<'db>,
    cursor: Option<&CursorScope<'db>>,
    receiver: Type<'db>,
    extension: (MemberId<'db>, ExtensionKind),
) -> bool {
    cursor.is_none_or(|cursor| {
        vlie_inference_bodies::extensions_accepting(
            site.access.db,
            cursor.func,
            receiver,
            &[extension],
        )
        .contains(&true)
    })
}
