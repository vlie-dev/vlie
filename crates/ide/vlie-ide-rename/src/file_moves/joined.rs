// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What a move joins. A file and a class that a move puts in one package
//! reach each other's package-private and protected declarations (JLS 6.6.1),
//! which can then be overridden, be called or give a name another meaning.
//! And a name a package gains comes before the one a wildcard import gives
//! (JLS 6.4.1). Such a move is refused, because the code would not compile or
//! would do something else.

use rowan::TextRange;
use rustc_hash::{FxHashMap, FxHashSet};
use salsa::Database as _;
use smol_str::SmolStr;
use vlie_declaration_index::ClassViewKey;
use vlie_declaration_types::{MemberDecl, MemberDeclKind};
use vlie_hir_queries::{DefKind, Expr, ExprId, FunctionLoc, InferenceResult, MemberId};
use vlie_item_tree::{Modifiers, TypeRef, Visibility};
use vlie_parse_queries::SyntaxNode;
use vlie_salsa::{Db, DeclOrigin, SourceFile, TypeId};

use super::packages::Plan;
use super::reach::User;
use super::signature_compatibility::{takes, throws_more};
use super::uses::{is_callable, is_selected};
use super::{package_of, packages};
use crate::access::{Access, is_body_class};
use crate::implementation::{all_supertypes, class_of, collide, overridden};
use crate::imports::ImportBlock;
use crate::member_stub::Declared;
use crate::navigation::{file_bodies, symbol_view, type_decl};
use crate::references::ReferenceKind;
use crate::rename::{RenameError, local_changes, surroundings};

const NEW_OVERRIDE: RenameError = RenameError::NotRenamable {
    reason: "a package-private method that a subclass in the new package would then override",
};

const NEW_OVERLOAD: RenameError = RenameError::NotRenamable {
    reason: "a declaration that a call in the new package could then mean instead of its own",
};

const NEW_MEMBER: RenameError = RenameError::NotRenamable {
    reason: "a package-private member that a subclass would inherit in place of another \
             declaration it names",
};

const NEW_NAME: RenameError = RenameError::NotRenamable {
    reason: "a declaration whose name another one that a wildcard import brings has in the new \
             package",
};

/// The names a package gains, and whether each is a class or a callable.
type Gained<'p, 'db> = FxHashMap<&'p str, FxHashMap<&'p str, Vec<Option<&'p DefKind<'db>>>>>;

impl<'db> Plan<'_, 'db> {
    /// Refuse a move after which a declaration that comes into reach changes
    /// what code of its new package means.
    pub(super) fn check_joined(&self) -> Result<(), RenameError> {
        let db = self.db;
        let mut gained: Gained<'_, 'db> = FxHashMap::default();
        for name in &self.names {
            gained
                .entry(&name.new_package)
                .or_default()
                .entry(&name.new)
                .or_default()
                .push(name.symbol.as_ref());
        }
        let words = self.joining_words();
        for &id in &self.files {
            let Some(file) = db.lookup_file(id) else {
                continue;
            };
            let moves = self.old_packages.contains_key(&id);
            // A file that stays uses only what spells one of these.
            if !moves && !crate::may_spell(db, file, &words) {
                continue;
            }
            db.unwind_if_revision_cancelled();
            self.check_gained_names(file, moves, &gained)?;
            let user = User::of(self, file);
            if moves || gained.contains_key(user.lands.as_str()) {
                user.check_overrides_joined()?;
                user.check_calls_joined()?;
            }
        }
        Ok(())
    }

    /// The names of the declarations that move, and of the members that only
    /// some code reaches.
    fn joining_words(&self) -> Vec<SmolStr> {
        let db = self.db;
        let mut words: FxHashSet<SmolStr> =
            self.names.iter().map(|name| name.new.clone()).collect();
        for file in self
            .old_packages
            .keys()
            .filter_map(|&id| db.lookup_file(id))
        {
            db.unwind_if_revision_cancelled();
            let view = symbol_view(db, file);
            for class in vlie_inference_bodies::file_named_types(db, file) {
                let decl = type_decl(db, view, class);
                words.extend(
                    decl.members(db)
                        .iter()
                        .filter(|member| is_hidden(member.visibility))
                        .map(|member| SmolStr::new(member.name.as_str())),
                );
            }
        }
        words.into_iter().collect()
    }

    /// Refuse a move that gives a package a name that `file` has from a
    /// wildcard import, or from one that every file has.
    fn check_gained_names(
        &self,
        file: SourceFile,
        moves: bool,
        gained: &Gained<'_, 'db>,
    ) -> Result<(), RenameError> {
        let db = self.db;
        let id = file.file_id(db);
        let (leaves, lands) = (package_of(db, file), self.lands(id, file));
        let view = symbol_view(db, file);
        let block = ImportBlock::of(db, file);
        let language = file.language(db);
        let wildcards: Vec<&str> = block
            .imports()
            .iter()
            .filter_map(|import| import.path.strip_suffix(".*"))
            .collect();
        let gains = |package: &str, name: &str, symbol: &DefKind<'db>| {
            gained
                .get(package)
                .and_then(|names| names.get(name))
                .is_some_and(|with| with.iter().any(|other| same_kind(db, view, symbol, *other)))
        };
        if !moves
            && !gained.contains_key(lands.as_str())
            && !gained
                .keys()
                .any(|package| wildcards.contains(&packages::spelled(language, package).as_ref()))
        {
            return Ok(());
        }
        let root = vlie_parse_queries::queries::full_cst(db, file).cst();
        let index = crate::references::file_references(db, file);
        for (symbol, uses) in index.iter() {
            let Some((package, name, declared_in)) = self.top_level_name(file, symbol) else {
                continue;
            };
            // The move itself imports what it parts from the file.
            let imported = package == lands
                || moves && package == leaves
                || declared_in.is_some_and(|id| self.old_packages.contains_key(&id))
                || block
                    .imports()
                    .iter()
                    .any(|import| import.path == packages::qualified(language, &package, &name));
            if imported
                || !uses
                    .iter()
                    .any(|&(range, kind)| is_simple(&root, range, kind))
            {
                continue;
            }
            let taken = gains(&lands, &name, symbol)
                || moves && self.has(file, &lands, &name, symbol)
                || wildcards.iter().any(|wildcard| {
                    let wildcard = wildcard.replace('`', "");
                    wildcard != package && gains(&wildcard, &name, symbol)
                });
            if taken {
                return Err(NEW_NAME);
            }
        }
        Ok(())
    }

    /// The package and the name of `symbol`, a top-level declaration that
    /// `file` uses, and the file it is in.
    fn top_level_name(
        &self,
        file: SourceFile,
        symbol: &DefKind<'db>,
    ) -> Option<(SmolStr, SmolStr, Option<vlie_core::FileId>)> {
        let db = self.db;
        let (owner, callable) = match *symbol {
            DefKind::Type(owner) => (owner, false),
            DefKind::Function(m) | DefKind::Property(m) => (m.owner, true),
            _ => return None,
        };
        let view = symbol_view(db, file);
        let fqn = owner.fqn(db);
        let name = if callable {
            if !file.language(db).is_kotlin()
                || !type_decl(db, view, owner).is_kotlin_file_facade(db)
            {
                return None;
            }
            crate::navigation::def_name(db, view, symbol)?
        } else {
            let [name] = &fqn.class_path[..] else {
                return None;
            };
            name.clone()
        };
        let declared_in = match owner.origin(db) {
            DeclOrigin::Source(id) => Some(id),
            _ => None,
        };
        Some((fqn.package, name, declared_in))
    }

    /// Whether a file that stays in `package` declares there a `name` of the
    /// kind of `symbol`, for the file `user` that comes to it.
    fn has(&self, user: SourceFile, package: &str, name: &str, symbol: &DefKind<'db>) -> bool {
        let db = self.db;
        if is_callable(symbol) {
            return crate::callables::kotlin_callables(
                db,
                user,
                crate::callables::CallableLookup::Name(name),
            )
            .into_iter()
            .filter(|callable| callable.package == package)
            .any(|callable| {
                let other = match callable.target {
                    crate::callables::CallableTarget::Function(m) => DefKind::Function(m),
                    crate::callables::CallableTarget::Property(m) => DefKind::Property(m),
                    _ => return false,
                };
                same_kind(db, symbol_view(db, user), symbol, Some(&other))
            });
        }
        vlie_declaration_index::ScopedTypeIndex::new(db, user.file_id(db))
            .lookup(package, name)
            .iter()
            .any(|&class| !self.leaves(class))
    }
}

/// Whether a use of `symbol` could mean `other` of the same name.
fn same_kind<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    symbol: &DefKind<'db>,
    other: Option<&DefKind<'db>>,
) -> bool {
    let count = |member: &MemberId<'db>| {
        crate::moniker::param_type_refs(db, view, member.owner, member.index).len()
    };
    match (symbol, other) {
        (DefKind::Function(symbol), Some(DefKind::Function(other))) => {
            count(symbol) == count(other)
        }
        (DefKind::Property(_), Some(DefKind::Property(_)))
        | (DefKind::Type(_), Some(DefKind::Type(_) | DefKind::TypeAlias(_))) => true,
        _ => false,
    }
}

/// Whether the use at `range` writes the name alone.
fn is_simple(root: &SyntaxNode, range: TextRange, kind: ReferenceKind) -> bool {
    kind != ReferenceKind::Import
        && vlie_parse_queries::positioning::token_at_offset(root, range.start())
            .right_biased()
            .is_some_and(|name| !is_selected(&name))
}

/// Whether some code outside the class can't reach a member.
fn is_hidden(visibility: Visibility) -> bool {
    matches!(
        visibility,
        Visibility::PackagePrivate | Visibility::Protected
    )
}

/// The classes of a file with the supertypes that come to its package.
type Inherited<'db> = FxHashMap<TypeId<'db>, Vec<TypeId<'db>>>;

/// The namespaces of JLS 6.5: a field hides no method of its name.
#[derive(Clone, Copy)]
enum Space {
    Value,
    Method,
    Type,
}

impl Space {
    fn of(symbol: &DefKind<'_>) -> Option<Self> {
        match symbol {
            DefKind::Function(_) => Some(Space::Method),
            DefKind::Field(_) | DefKind::Property(_) => Some(Space::Value),
            DefKind::Type(_) => Some(Space::Type),
            _ => None,
        }
    }
}

impl<'db> User<'_, 'db> {
    /// Whether the move puts the file and the class `owner`, of another
    /// package so far, in one package.
    fn joins(&self, owner: TypeId<'db>) -> bool {
        let db = self.plan.db;
        let package = owner.fqn(db).package;
        let lands = match owner.origin(db) {
            DeclOrigin::Source(id) => match db.lookup_file(id) {
                Some(file) => self.plan.lands(id, file),
                None => return false,
            },
            DeclOrigin::Bytecode => package.clone(),
            _ => return false,
        };
        package != self.package && lands == self.lands
    }

    /// Refuse a method that comes to replace a package-private one, and a
    /// name that comes to mean an inherited member.
    fn check_overrides_joined(&self) -> Result<(), RenameError> {
        let db = self.plan.db;
        let mut inherited: Inherited<'db> = FxHashMap::default();
        for class in self.classes() {
            let bases: Vec<TypeId<'db>> = all_supertypes(db, self.view, class)
                .into_iter()
                .filter(|&base| self.joins(base))
                .collect();
            if bases.is_empty() {
                continue;
            }
            if self
                .members(class)
                .into_iter()
                .any(|member| self.replaces_one_of(member, &bases))
            {
                return Err(NEW_OVERRIDE);
            }
            inherited.insert(class, bases);
        }
        let stay = self.names_stay_outside(&inherited) && self.locals_stay(&inherited);
        if inherited.is_empty() || stay {
            Ok(())
        } else {
            Err(NEW_MEMBER)
        }
    }

    /// Whether no simple name in a class of `inherited` means a declaration
    /// around the class that a member it comes to inherit has the name of.
    fn names_stay_outside(&self, inherited: &Inherited<'db>) -> bool {
        let db = self.plan.db;
        let root = vlie_parse_queries::queries::full_cst(db, self.file).cst();
        let index = crate::references::file_references(db, self.file);
        index.iter().all(|(symbol, uses)| {
            let (Some(space), Some(name)) = (
                Space::of(symbol),
                crate::navigation::def_name(db, self.view, symbol),
            ) else {
                return true;
            };
            let hiding: FxHashSet<TypeId<'db>> = inherited
                .iter()
                .filter(|(_, bases)| bases.iter().any(|&base| self.hides(base, space, &name)))
                .map(|(&class, _)| class)
                .collect();
            if hiding.is_empty() {
                return true;
            }
            let owner = match *symbol {
                DefKind::Type(class) => {
                    vlie_declaration_index::enclosing_class_type_id_in(db, self.view, class)
                }
                _ => vlie_analysis_symbols::symbol::owner_of(symbol),
            };
            uses.iter()
                .filter(|&&(range, kind)| is_simple(&root, range, kind))
                .all(|&(range, _)| {
                    let classes = Access::at(db, self.file, &root, range.end()).classes;
                    let means = classes.iter().position(|&class| {
                        owner.is_some_and(|owner| {
                            class == owner || all_supertypes(db, self.view, class).contains(&owner)
                        })
                    });
                    !classes[..means.unwrap_or(classes.len())]
                        .iter()
                        .any(|class| hiding.contains(class))
                })
        })
    }

    /// Whether no field that a class of `inherited` comes to inherit hides a
    /// local around the class that code in it uses.
    fn locals_stay(&self, inherited: &Inherited<'db>) -> bool {
        let db = self.plan.db;
        inherited.iter().all(|(&class, bases)| {
            surroundings(db, class)
                .into_iter()
                .filter_map(|(around, body)| Some((around, body?)))
                .all(|(around, body)| {
                    let lowered = vlie_hir_queries::function_body(db, body);
                    let names: FxHashSet<&str> = lowered
                        .body
                        .bindings
                        .iter()
                        .map(|(_, binding)| binding.name.as_str())
                        .filter(|name| {
                            bases
                                .iter()
                                .any(|&base| self.hides(base, Space::Value, name))
                        })
                        .collect();
                    names.into_iter().all(|name| {
                        !local_changes(db, body, around, name, |_, through| through == class)
                    })
                })
        })
    }

    /// Whether `base` declares a package-private member `name` of `space`.
    fn hides(&self, base: TypeId<'db>, space: Space, name: &str) -> bool {
        let db = self.plan.db;
        if matches!(space, Space::Type) {
            return vlie_declaration_index::declared_nested_type_id_in(db, self.view, base, name)
                .is_some_and(|ty| self.declared(ty, None) == Some(Visibility::PackagePrivate));
        }
        type_decl(db, self.view, base)
            .members_by_name(db, &vlie_item_tree::Name::new(name))
            .iter()
            .filter(|member| {
                matches!(
                    (space, &member.kind),
                    (Space::Method, MemberDeclKind::Method { .. })
                        | (Space::Value, MemberDeclKind::Field { .. })
                )
            })
            .any(|member| {
                self.declared(base, Some(member.member_index)) == Some(Visibility::PackagePrivate)
            })
    }

    /// Whether `symbol` would override or hide a package-private method of
    /// one of `bases`, supertypes that join its package, or the language
    /// would refuse the two together (JLS 8.4.8).
    fn replaces_one_of(&self, symbol: DefKind<'db>, bases: &[TypeId<'db>]) -> bool {
        let db = self.plan.db;
        let reached = |above: MemberId<'db>| {
            bases.contains(&above.owner)
                && self.declared(above.owner, Some(above.index)) == Some(Visibility::PackagePrivate)
        };
        if overridden(db, self.view, symbol)
            .into_iter()
            .any(|above| matches!(above, DefKind::Function(above) if reached(above)))
        {
            return true;
        }
        // A static or private method overrides none, and one with the same
        // erasure only stands in the way.
        let (DefKind::Function(method), Some(name)) =
            (symbol, crate::navigation::def_name(db, self.view, &symbol))
        else {
            return false;
        };
        bases.iter().any(|&base| {
            type_decl(db, self.view, base)
                .members_by_name(db, &vlie_item_tree::Name::new(name.clone()))
                .iter()
                .filter(|above| matches!(above.kind, MemberDeclKind::Method { .. }))
                .map(|above| MemberId::new(base, above.member_index))
                .any(|above| {
                    reached(above)
                        && collide(db, self.view, method, above)
                        && !self.hides_or_ignores(method, above)
                })
        })
    }

    /// Whether the class of `method` can have it beside the method `above`,
    /// which is static and has the same parameters.
    fn hides_or_ignores(&self, method: MemberId<'db>, above: MemberId<'db>) -> bool {
        let db = self.plan.db;
        let root = vlie_parse_queries::queries::full_cst(db, self.file).cst();
        let access = Access::at(db, self.file, &root, rowan::TextSize::default());
        let Some(hidden) = Declared::read(&access, above) else {
            return false;
        };
        let is_static = |declared: &Declared| declared.modifiers.contains(Modifiers::STATIC);
        // Kotlin gives no static method to a subclass.
        if self.file.language(db).is_kotlin() {
            return is_static(&hidden);
        }
        // One static method hides another with the same result.
        Declared::read(&access, method).is_some_and(|own| {
            is_static(&hidden)
                && is_static(&own)
                && own.visibility != Visibility::Private
                && !hidden.modifiers.contains(Modifiers::FINAL)
                && matches!(own.returns, None | Some(TypeRef::Primitive(_)))
                && own.returns == hidden.returns
                && !throws_more(db, self.view, (method, own.throws.len()), above, self.file)
        })
    }

    /// Refuse a call that a method or a constructor which comes into reach
    /// could take.
    fn check_calls_joined(&self) -> Result<(), RenameError> {
        let db = self.plan.db;
        let mut hidden = FxHashMap::default();
        let subclasses: FxHashSet<TypeId<'db>> = self
            .classes()
            .into_iter()
            .flat_map(|class| all_supertypes(db, self.view, class))
            .collect();
        for body in file_bodies(db, self.file) {
            db.unwind_if_revision_cancelled();
            let inference = vlie_inference_bodies::inference(db, body);
            let lowered = vlie_hir_queries::function_body(db, body);
            let created = inference.constructor_resolutions().iter();
            let calls = inference
                .call_resolutions
                .iter()
                .chain(created.map(|(expr, target)| (*expr, target)));
            for (call, target) in calls {
                let (DefKind::Function(member) | DefKind::Constructor(member)) = target.kind else {
                    continue;
                };
                let (receiver, arguments) = match &lowered.body.exprs[call] {
                    Expr::Call { receiver, args, .. } => (*receiver, &args[..]),
                    Expr::New { args, .. } | Expr::NewAnonymous { args, .. } => (None, &args[..]),
                    _ => continue,
                };
                let class = receiver
                    .and_then(|receiver| class_of(db, inference.expr_types.get(receiver)?))
                    .unwrap_or(member.owner);
                let constructor = matches!(target.kind, DefKind::Constructor(_));
                let others = hidden
                    .entry((class, member, constructor))
                    .or_insert_with(|| {
                        self.hidden_overloads(class, member, constructor, &subclasses)
                    });
                if others
                    .iter()
                    .any(|&other| self.could_take(other, arguments, body, &inference))
                {
                    return Err(NEW_OVERLOAD);
                }
            }
        }
        Ok(())
    }

    /// The methods of `class` and its supertypes, or the constructors of the
    /// class of `target`, that share the name of `target` and that the file
    /// comes to reach.
    fn hidden_overloads(
        &self,
        class: TypeId<'db>,
        target: MemberId<'db>,
        constructor: bool,
        subclasses: &FxHashSet<TypeId<'db>>,
    ) -> Vec<MemberId<'db>> {
        let db = self.plan.db;
        let Some(name) = self.member(target).map(|target| target.name) else {
            return Vec::new();
        };
        let mut owners = vec![if constructor { target.owner } else { class }];
        if !constructor {
            owners.extend(all_supertypes(db, self.view, class));
        }
        owners.retain(|&owner| self.joins(owner));
        let mut found = Vec::new();
        for owner in owners {
            let decl = type_decl(db, self.view, owner);
            let members = decl.members(db);
            found.extend(
                members
                    .iter()
                    .filter(|other| match other.kind {
                        MemberDeclKind::Constructor { .. } => constructor,
                        MemberDeclKind::Method { .. } => !constructor && other.name == name,
                        _ => false,
                    })
                    .map(|other| MemberId::new(owner, other.member_index))
                    .filter(|&other| {
                        other != target
                            && match self.declared(owner, Some(other.index)) {
                                Some(Visibility::PackagePrivate) => true,
                                // A subclass reaches it already.
                                Some(Visibility::Protected) => !subclasses.contains(&owner),
                                _ => false,
                            }
                    }),
            );
        }
        found
    }

    /// Whether a call with `arguments` can mean `other`.
    fn could_take(
        &self,
        other: MemberId<'db>,
        arguments: &[ExprId<'db>],
        body: FunctionLoc<'db>,
        inference: &InferenceResult<'db>,
    ) -> bool {
        let db = self.plan.db;
        let kotlin = self.file.language(db).is_kotlin();
        if !takes(db, self.view, other, arguments.len(), kotlin) {
            return false;
        }
        let parameters = crate::moniker::param_type_refs(db, self.view, other.owner, other.index);
        if parameters.len() != arguments.len() {
            return true;
        }
        let declaring = match other.owner.origin(db) {
            DeclOrigin::Source(file) => db.lookup_file(file),
            _ => None,
        };
        let imports = vlie_name_resolution::file_import_map(db, declaring.unwrap_or(self.file));
        let lowered = vlie_hir_queries::function_body(db, body);
        let mut checker = vlie_inference_bodies::SubtypeChecker::new(db, self.view);
        arguments
            .iter()
            .zip(&parameters)
            .all(|(&argument, parameter)| {
                // These take their type from the parameter.
                if matches!(
                    lowered.body.exprs[argument],
                    Expr::Lambda { .. } | Expr::MethodRef { .. }
                ) {
                    return true;
                }
                let expected = vlie_inference_bodies::resolve_member_type_ref(
                    db,
                    &imports,
                    other.owner,
                    other.index,
                    parameter,
                );
                match (inference.expr_types.get(argument), expected) {
                    (Some(actual), Some(expected)) if !expected.has_type_param(db) => {
                        checker.is_assignable(actual, expected)
                    }
                    _ => true,
                }
            })
    }

    fn member(&self, member: MemberId<'db>) -> Option<MemberDecl> {
        let db = self.plan.db;
        if !is_body_class(db, member.owner) {
            return type_decl(db, self.view, member.owner).member(db, member.index);
        }
        None
    }
}
