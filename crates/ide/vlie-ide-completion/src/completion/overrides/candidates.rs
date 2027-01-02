// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The inherited members a class can still override (JLS 8.4.8, Kotlin's
//! `open`, `abstract` and interface members).

use rowan::TextRange;
use rustc_hash::{FxHashMap, FxHashSet};
use smol_str::SmolStr;
use vlie_core::Language;
use vlie_declaration_types::MemberDeclKind;
use vlie_hir_queries::{DefKind, MemberId};
use vlie_item_tree::{MemberItem, Modifiers, Visibility};
use vlie_salsa::{Db, DeclOrigin, TypeId, WellKnownType};
use vlie_syntax_kind::SyntaxKind;
use vlie_type_model::{Type, TypeKind};

use super::super::unlowered::declared_inner_class;
use super::super::{CompletionItem, CompletionKind, Site};
use super::position::{Keyword, OverridePosition};
use crate::access::is_body_class;
use crate::implementation::all_supertypes;
use crate::member_stub::{self, Inherited};
use crate::navigation::{def_target, is_type_declaration, source_type, type_decl};
use crate::symbol::SymbolId;

/// The class whose body `position` is in.
fn class_of_body<'db>(site: &Site<'db>, position: &OverridePosition) -> Option<TypeId<'db>> {
    let db = site.access.db;
    let file = site.access.file;
    let owner = position.body.parent()?;
    let local = owner
        .ancestors()
        .skip(1)
        .any(|a| matches!(a.kind(), SyntaxKind::BLOCK | SyntaxKind::KT_BLOCK));
    if is_type_declaration(owner.kind()) && !local {
        return source_type(db, file, &owner);
    }
    declared_inner_class(db, &crate::navigation::file_bodies(db, file), &owner)
}

/// The name of the declaration being typed, which overrides nothing yet: a
/// member at the cursor with no parameter list, type or value.
fn half_written(position: &OverridePosition, replace: TextRange) -> Option<SmolStr> {
    let token = position
        .body
        .descendants_with_tokens()
        .filter_map(rowan::NodeOrToken::into_token)
        .find(|t| t.text_range().start() == replace.start() && t.kind() == SyntaxKind::IDENT)?;
    let declaration = token
        .parent_ancestors()
        .take_while(|n| *n != position.body)
        .find(|n| {
            matches!(
                n.kind(),
                SyntaxKind::KT_FUN_DECL | SyntaxKind::KT_PROPERTY_DECL
            )
        })?;
    let complete = declaration.children_with_tokens().any(|child| {
        matches!(
            child.kind(),
            SyntaxKind::KT_PARAM_LIST | SyntaxKind::COLON | SyntaxKind::EQ
        )
    });
    (!complete).then(|| token.text().into())
}

/// Whether `body` is a Kotlin interface's.
fn is_interface_body(body: &vlie_parse_queries::SyntaxNode) -> bool {
    body.parent().is_some_and(|class| {
        class
            .children_with_tokens()
            .take_while(|child| child.kind() != SyntaxKind::KT_CLASS_BODY)
            .filter_map(rowan::NodeOrToken::into_token)
            .any(|token| token.text() == "interface")
    })
}

/// Whether a method is one of `java.lang.Object`'s public ones, which no
/// interface may implement (JLS 9.4.1.2; Kotlin's `Any` likewise).
fn is_object_method<'db>(
    site: &Site<'db>,
    m: &vlie_inference_bodies::InheritedMethod<'db>,
) -> bool {
    let parameters = || {
        crate::render::parameters(
            site.access.db,
            site.access.view,
            MemberId::new(m.owner, m.index),
        )
    };
    match m.name.as_str() {
        "hashCode" | "toString" => parameters().is_empty(),
        "equals" => matches!(
            parameters().as_slice(),
            [(_, ty)] if matches!(
                crate::render::source_type_text(ty, false).trim_end_matches('?'),
                "Object" | "java.lang.Object" | "Any" | "kotlin.Any"
            )
        ),
        _ => false,
    }
}

/// A member's name and parameter erasures, which an override shares.
type Key = (SmolStr, Box<[String]>);

pub(super) fn items<'db>(
    site: &Site<'db>,
    position: &OverridePosition,
    replace: TextRange,
) -> Vec<CompletionItem> {
    let db = site.access.db;
    let Some(class) = class_of_body(site, position) else {
        return Vec::new();
    };
    let half = half_written(position, replace);
    let mut found = Vec::new();
    let kotlin = site.access.file.language(db) != Language::Java;
    let functions = matches!(position.keyword, Keyword::Unwritten | Keyword::Fun);
    let property = kotlin && position.keyword != Keyword::Fun;
    let interface = position.written.interface || kotlin && is_interface_body(&position.body);
    // A property of a Java class is among its methods.
    found.extend(
        methods(site, class, half.as_ref(), interface)
            .into_iter()
            .filter(|inherited| {
                if inherited.is_property() {
                    property
                } else {
                    functions
                }
            }),
    );
    if property {
        let named: FxHashSet<SmolStr> = found
            .iter()
            .filter(|inherited| inherited.is_property())
            .filter_map(|inherited| mapped_name(site, inherited))
            .collect();
        found.extend(
            properties(site, class, half.as_ref())
                .into_iter()
                // A `val` can't override a `var`; a `var` overrides either.
                .filter(|(_, is_var)| position.keyword != Keyword::Val || !*is_var)
                .map(|(inherited, _)| inherited)
                .filter(|inherited| {
                    named.is_empty()
                        || declared_name(site, inherited.member)
                            .is_none_or(|name| !named.contains(&name))
                }),
        );
    }
    let mut shown = FxHashSet::default();
    found
        .into_iter()
        .filter_map(|inherited| {
            let item = item(site, class, inherited, position)?;
            shown
                .insert((item.label.clone(), item.detail.clone()))
                .then_some(item)
        })
        .collect()
}

/// The language of the source file that declares `owner`.
fn source_language(db: &dyn Db, owner: TypeId<'_>) -> Option<Language> {
    match owner.origin(db) {
        DeclOrigin::Source(file)
        | DeclOrigin::Local { file, .. }
        | DeclOrigin::Anonymous { file, .. } => Some(db.lookup_file(file)?.language(db)),
        _ => None,
    }
}

/// Whether a subclass written in `target` may override a member of `owner`
/// with `modifiers`.
fn overridable(
    db: &dyn Db,
    target: Language,
    owner: TypeId<'_>,
    from_interface: bool,
    modifiers: Modifiers,
) -> bool {
    if modifiers.contains(Modifiers::FINAL) || modifiers.contains(Modifiers::STATIC) {
        return false;
    }
    // Kotlin reads its own declarations as final unless they say otherwise; a
    // Java file reads them through their JVM projection, which says `final`.
    if target == Language::Java
        || source_language(db, owner).is_none_or(|language| language == Language::Java)
    {
        return true;
    }
    from_interface
        || modifiers.contains(Modifiers::OPEN)
        || modifiers.contains(Modifiers::ABSTRACT)
        || modifiers.contains(Modifiers::OVERRIDE)
}

/// Whether Kotlin's `Any` lacks the `java.lang.Object` method `name`.
fn hidden_from_kotlin(db: &dyn Db, owner: TypeId<'_>, name: &str) -> bool {
    owner.is(db, WellKnownType::JavaLangObject)
        && !matches!(name, "equals" | "hashCode" | "toString")
}

/// The name of the property or method that `member` is.
fn declared_name<'db>(site: &Site<'db>, member: MemberId<'db>) -> Option<SmolStr> {
    let decl = type_decl(site.access.db, site.access.view, member.owner);
    let found = decl.member(site.access.db, member.index)?;
    Some(found.name.as_str().into())
}

/// The name Kotlin gives the Java method that `inherited` is.
fn mapped_name<'db>(site: &Site<'db>, inherited: &Inherited<'db>) -> Option<SmolStr> {
    let (DefKind::Property(member) | DefKind::Function(member)) = inherited.mapped? else {
        return None;
    };
    declared_name(site, member)
}

/// The declaration in a Kotlin collection, or another Kotlin type that a Java
/// class stands for, that the Java method `method` is to Kotlin:
/// `Collection.size` for `java.util.Collection.size()`, and `MutableList.removeAt`
/// for `java.util.List.remove(int)`.
fn mapped_member<'db>(site: &Site<'db>, method: MemberId<'db>) -> Option<DefKind<'db>> {
    let (db, view) = (site.access.db, site.access.view.declared());
    let kotlin = vlie_name_resolution::kotlin_side(db, view, method.owner)?;
    let id = SymbolId::of_in(db, view, &DefKind::Function(method))?;
    let found = std::iter::once(kotlin)
        .chain(all_supertypes(db, view, kotlin))
        .find_map(|owner| id.in_owner(db, view, owner))?;
    // A property and its getter have one JVM identity.
    Some(crate::symbol::declared_symbol(db, view, &found))
}

/// Whether the method `m` is no function to Kotlin: an accessor of a compiled
/// Kotlin property, or another method kotlinc adds to a class.
fn generated_by_kotlinc<'db>(
    site: &Site<'db>,
    m: &vlie_inference_bodies::InheritedMethod<'db>,
) -> bool {
    let decl = type_decl(site.access.db, site.access.view, m.owner);
    decl.kotlin_declaration(m.index)
        == Some(vlie_declaration_types::KotlinMemberDeclaration::Generated)
}

/// The key of the inherited or declared method `m`.
fn key_of<'db>(site: &Site<'db>, m: &vlie_inference_bodies::InheritedMethod<'db>) -> Key {
    let (db, view) = (site.access.db, site.access.view);
    // A Kotlin class reaches `java.lang.Object` as `Any` alone, and so sees no
    // erasures of its methods.
    let own = || {
        vlie_hir_queries::class_type_params(db, view, m.owner)
            .is_empty()
            .then(|| {
                vlie_inference_bodies::erased_parameter_names_given(
                    db, view, m.owner, m.index, None,
                )
            })
            .flatten()
    };
    let erasures = m.erasures.clone().or_else(own).map_or_else(
        || {
            // An unresolved parameter cannot prove two methods differ, so the
            // written types tell them apart.
            crate::render::parameters(db, view, MemberId::new(m.owner, m.index))
                .iter()
                .map(|(_, ty)| crate::render::source_type_text(ty, false))
                .collect()
        },
        |erasures| jvm_names(site, &erasures),
    );
    (m.name.as_str().into(), erasures)
}

/// The methods `class` inherits and can override, of an interface's body when
/// `interface`.
fn methods<'db>(
    site: &Site<'db>,
    class: TypeId<'db>,
    half: Option<&SmolStr>,
    interface: bool,
) -> Vec<Inherited<'db>> {
    let db = site.access.db;
    let target = site.access.file.language(db);
    let closure = vlie_inference_bodies::inherited_method_closure(db, site.access.view, class);
    let mut declared: FxHashSet<Key> = FxHashSet::default();
    let own_properties = own_properties(site, class, half);
    // Groups keep the closure's order, so the list doesn't depend on a hash.
    let mut order: Vec<Key> = Vec::new();
    let mut groups: FxHashMap<Key, Vec<&vlie_inference_bodies::InheritedMethod<'db>>> =
        FxHashMap::default();
    for m in &closure.methods {
        if m.owner == class {
            let typing = half.is_some_and(|half| half.as_str() == m.name.as_str())
                && m.erasures.as_ref().is_some_and(|e| e.is_empty());
            if !typing {
                declared.insert(key_of(site, m));
            }
            continue;
        }
        if m.is_static || m.visibility == Visibility::Private {
            continue;
        }
        if interface && is_object_method(site, m) {
            continue;
        }
        if target != Language::Java
            && (hidden_from_kotlin(db, m.owner, m.name.as_str()) || generated_by_kotlinc(site, m))
        {
            continue;
        }
        let key = key_of(site, m);
        groups
            .entry(key.clone())
            .or_insert_with(|| {
                order.push(key);
                Vec::new()
            })
            .push(m);
    }
    order
        .into_iter()
        .filter(|key| !declared.contains(key))
        .filter_map(|key| {
            let group = groups.get(&key)?;
            // The most derived declaration is the one a subclass overrides.
            let chosen = group.iter().copied().find(|m| {
                !group.iter().any(|other| {
                    other.owner != m.owner
                        && all_supertypes(db, site.access.view, other.owner).contains(&m.owner)
                })
            })?;
            let from_interface = closure.is_interface(chosen.owner);
            if !overridable(db, target, chosen.owner, from_interface, chosen.modifiers) {
                return None;
            }
            let inherited = Inherited {
                member: MemberId::new(chosen.owner, chosen.index),
                is_abstract: chosen.is_abstract,
                from_interface,
                mapped: (target != Language::Java)
                    .then(|| {
                        group
                            .iter()
                            .find_map(|m| mapped_member(site, MemberId::new(m.owner, m.index)))
                    })
                    .flatten(),
            };
            let overridden_here = match inherited.mapped {
                Some(DefKind::Property(_)) => {
                    mapped_name(site, &inherited).is_some_and(|name| own_properties.contains(&name))
                }
                Some(DefKind::Function(member)) => {
                    mapped_key(site, class, member).is_some_and(|key| declared.contains(&key))
                }
                _ => false,
            };
            (!overridden_here).then_some(inherited)
        })
        .collect()
}

/// `erasures`, each Kotlin class by the JVM class it is: `kotlin.Any.equals`
/// and `java.lang.Object.equals` are one method.
fn jvm_names(site: &Site<'_>, erasures: &[String]) -> Box<[String]> {
    let platform = site.access.view.target_platform(site.access.db);
    erasures
        .iter()
        .map(|name| vlie_declaration_types::jvm_mapped_name(name, platform).to_owned())
        .collect()
}

/// The key of the Kotlin function `member`, which a Java method of `class` is
/// to Kotlin. Its parameter types differ from the Java ones, as `E` does from
/// the `Object` of `remove(Object)`, and an override has the Kotlin ones.
fn mapped_key<'db>(site: &Site<'db>, class: TypeId<'db>, member: MemberId<'db>) -> Option<Key> {
    let (db, view) = (site.access.db, site.access.view);
    let inherited = member_stub::inherited_type(&site.access, class, member.owner)?;
    let TypeKind::Applied { args, .. } = inherited.kind(db) else {
        return None;
    };
    // A supertype takes no projection as an argument, and a raw one none.
    let args = args
        .iter()
        .map(|arg| arg.inner())
        .collect::<Option<Vec<Type<'db>>>>()?;
    let args = (!args.is_empty()).then_some(args.as_slice());
    let erasures = vlie_inference_bodies::erased_parameter_names_given(
        db,
        view,
        member.owner,
        member.index,
        args,
    )?;
    Some((declared_name(site, member)?, jvm_names(site, &erasures)))
}

/// The names of the properties `class` declares, without the one being typed.
fn own_properties<'db>(
    site: &Site<'db>,
    class: TypeId<'db>,
    half: Option<&SmolStr>,
) -> FxHashSet<SmolStr> {
    let db = site.access.db;
    let mut names: FxHashSet<SmolStr> = if is_body_class(db, class) {
        vlie_hir_queries::local_or_anon_members(db, class)
            .iter()
            .flat_map(|items| items.iter())
            .filter_map(|item| match item {
                MemberItem::Property(p) => Some(p.name.as_str().into()),
                _ => None,
            })
            .collect()
    } else {
        type_decl(db, site.access.view, class)
            .members(db)
            .iter()
            .filter(|m| matches!(m.kind, MemberDeclKind::Property { .. }))
            .map(|m| m.name.as_str().into())
            .collect()
    };
    if let Some(half) = half {
        names.remove(half);
    }
    names
}

/// The properties of Kotlin supertypes, which are no methods to Kotlin, each
/// with whether it is a `var`.
fn properties<'db>(
    site: &Site<'db>,
    class: TypeId<'db>,
    half: Option<&SmolStr>,
) -> Vec<(Inherited<'db>, bool)> {
    let db = site.access.db;
    let view = site.access.view;
    let closure = vlie_inference_bodies::inherited_method_closure(db, view, class);
    let mut seen = own_properties(site, class, half);
    let mut out = Vec::new();
    for &owner in closure.order.iter().filter(|&&owner| owner != class) {
        if is_body_class(db, owner) {
            continue;
        }
        let from_interface = closure.is_interface(owner);
        for member in type_decl(db, view, owner).members(db).iter() {
            let MemberDeclKind::Property { is_var, .. } = member.kind else {
                continue;
            };
            if member.visibility == Visibility::Private
                || !seen.insert(member.name.as_str().into())
                || !overridable(
                    db,
                    site.access.file.language(db),
                    owner,
                    from_interface,
                    member.modifiers,
                )
            {
                continue;
            }
            let is_abstract = member.modifiers.contains(Modifiers::ABSTRACT)
                || from_interface && !member.modifiers.contains(Modifiers::OPEN);
            out.push((
                Inherited {
                    member: MemberId::new(owner, member.member_index),
                    is_abstract,
                    from_interface,
                    mapped: None,
                },
                is_var,
            ));
        }
    }
    out
}

fn item<'db>(
    site: &Site<'db>,
    class: TypeId<'db>,
    inherited: Inherited<'db>,
    position: &OverridePosition,
) -> Option<CompletionItem> {
    let db = site.access.db;
    let rendered = member_stub::render(&site.access, class, inherited, &position.written)?;
    let decl = type_decl(db, site.access.view, inherited.member.owner);
    let found = decl.member(db, inherited.member.index);
    let property = found
        .as_ref()
        .is_some_and(|m| matches!(m.kind, MemberDeclKind::Property { .. }));
    let symbol = if property {
        DefKind::Property(inherited.member)
    } else {
        DefKind::Function(inherited.member)
    };
    let stub = rendered.stub.preceded_by(&position.comments);
    let insertion = super::plain(&stub, &vlie_formatter::FormatOptions::default());
    Some(CompletionItem {
        label: rendered.name,
        kind: if property || inherited.is_property() {
            CompletionKind::Property
        } else {
            CompletionKind::Method
        },
        detail: Some(rendered.signature),
        snippet: Some(insertion.snippet),
        import: None,
        insert: Some(insertion.text),
        deprecated: found
            .is_some_and(|m| m.annotations.iter().any(|a| a.simple_name_is("Deprecated"))),
        target: def_target(db, &symbol),
        symbol: SymbolId::of_in(db, site.access.view.declared(), &symbol),
        remove: position.remove,
        stub: Some(Box::new(stub)),
        // What the class must implement comes first.
        score: if inherited.is_abstract { 45 } else { 40 },
    })
}
