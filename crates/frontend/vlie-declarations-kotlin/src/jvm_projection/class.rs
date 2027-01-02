// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Class, companion-object static forwarding, and file-facade JVM projection.

#[cfg(feature = "test-utils")]
use std::cell::Cell;
use std::ops::Range;
use std::sync::Arc;

use rustc_hash::FxHashMap;
use smol_str::SmolStr;

use vlie_declaration_types::ItemLoc;
use vlie_item_tree::item_tree::{
    ClassItem, ClassKind, FieldItem, FileAstId, Item, ItemTree, MemberItem, Modifiers, Name,
    Nullability, TypeRef, Visibility,
};
use vlie_item_tree::jvm_names::{self, Container, JvmNameKind};

use super::members::{
    has_annotation, hidden, implicit_private_constructor, jvm_visibility, overload_params,
    with_primary_defaults,
};
use super::types::{Position, is_object};
use super::wildcards::WildcardPolicy;
use super::{AppendedMember, KotlinDecl, Members, Projector};

#[cfg(feature = "test-utils")]
thread_local! {
    static COMPANION_APPENDED_SCANS: Cell<usize> = const { Cell::new(0) };
}

#[cfg(feature = "test-utils")]
/// Reset companion-member scan work on this thread.
pub fn reset_companion_appended_scans() {
    COMPANION_APPENDED_SCANS.with(|count| count.set(0));
}

#[cfg(feature = "test-utils")]
/// Count of generated companion members scanned on this thread.
pub fn companion_appended_scans() -> usize {
    COMPANION_APPENDED_SCANS.with(Cell::get)
}

struct CompanionContext<'a> {
    companion: &'a ClassItem,
    projected: &'a ClassItem,
    outer: &'a ItemLoc,
    index: u32,
    path: &'a [Name],
    appended_range: Range<usize>,
}

impl Projector<'_> {
    /// The projection of `class`, the Kotlin class at `loc` whose class path
    /// is `path`.
    pub(super) fn class(&mut self, class: &ClassItem, loc: &ItemLoc, path: &[Name]) -> ClassItem {
        let saved_wildcards = self.wildcards;
        let saved_scope_len = self.class_scope.len();
        let inherits_outer_tp =
            loc.nesting.is_empty() || class.modifiers.contains(Modifiers::INNER);
        let saved_type_params = (!inherits_outer_tp).then(|| std::mem::take(&mut self.type_params));
        let saved_tp_len = self.type_params.len();
        self.wildcards = self.wildcards.apply(&class.annotations);
        self.class_scope = path.to_vec();
        self.type_params
            .extend(class.type_params.iter().map(|tp| tp.name.clone()));
        // An `actual` constructor has the defaults its `expect` one writes.
        let actualized;
        let class = if class.modifiers.contains(Modifiers::ACTUAL)
            && let Some(defaults) = (self.expected)(class.ast_id)
        {
            actualized = with_primary_defaults(class, &defaults);
            &actualized
        } else {
            class
        };
        let container = match class.kind {
            ClassKind::Object => Container::Object,
            ClassKind::CompanionObject => Container::Companion,
            _ => Container::Class,
        };
        let in_interface = class.kind == ClassKind::Interface;
        let record =
            class.kind == ClassKind::Class && has_annotation(&class.annotations, "JvmRecord");
        let components = if record {
            class
                .members
                .iter()
                .find_map(|m| match m {
                    MemberItem::Constructor(c) if c.modifiers.contains(Modifiers::PRIMARY) => {
                        let policy = self.wildcards.apply(&c.annotations).for_return_or_field();
                        Some(self.params(&c.params, policy))
                    }
                    _ => None,
                })
                .unwrap_or_default()
        } else {
            Box::default()
        };
        let mut members = Members {
            slots: Vec::with_capacity(class.members.len()),
            appended: Vec::new(),
        };
        for (index, member) in class.members.iter().enumerate() {
            let kotlin = KotlinDecl {
                loc: loc.clone(),
                member_index: Some(index as u32),
            };
            let slot = match member {
                MemberItem::Method(f) => {
                    self.method(f, container, in_interface, &kotlin, &mut members)
                }
                // An annotation class's parameter is an element, a method
                // named as the property, as `@Ann(value = "x")` names it.
                MemberItem::Property(p) if class.kind == ClassKind::AnnotationDecl => {
                    MemberItem::Method(self.annotation_element(p, class))
                }
                MemberItem::Property(p) => {
                    let mut member =
                        self.property(p, container, in_interface, &kotlin, &mut members);
                    if let MemberItem::Method(getter) = &mut member
                        && components.iter().any(|component| component.name == p.name)
                    {
                        getter.name = p.name.clone();
                        if let Some(entries) = self.names.get_mut(&p.ast_id) {
                            for jvm in entries {
                                if jvm.kind == JvmNameKind::Getter {
                                    jvm.name = SmolStr::new(p.name.as_str());
                                    jvm.suffix = SmolStr::default();
                                }
                            }
                        }
                    }
                    member
                }
                // An annotation class or `@JvmSynthetic` constructor has no
                // constructor Java can call.
                MemberItem::Constructor(c)
                    if class.kind == ClassKind::AnnotationDecl
                        || has_annotation(&c.annotations, "JvmSynthetic") =>
                {
                    hidden(c.ast_id)
                }
                MemberItem::Constructor(c) => {
                    let mut c = c.clone();
                    let overloads = overload_params(&c.params, &c.annotations);
                    // A sealed class's constructors are private on the JVM.
                    c.visibility = if class.modifiers.contains(Modifiers::SEALED) {
                        Visibility::Private
                    } else {
                        jvm_visibility(c.visibility)
                    };
                    let ctor_policy = self.wildcards.apply(&c.annotations);
                    c.throws = self.throws_of(&c.annotations);
                    c.params = self.params(&c.params, ctor_policy);
                    for params in overloads {
                        let mut copy = c.clone();
                        copy.params = self.params(&params, ctor_policy);
                        members.append(MemberItem::Constructor(copy), kotlin.clone());
                    }
                    MemberItem::Constructor(c)
                }
                MemberItem::Nested(nested) => {
                    let mut nested_path = path.to_vec();
                    if let Some(name) = &nested.name {
                        nested_path.push(name.clone());
                    } else if nested.kind == ClassKind::CompanionObject {
                        nested_path.push(Name::new("Companion"));
                    }
                    let appended_start = self.appended.len();
                    let projected =
                        self.class(nested, &loc.clone().nested(index as u32), &nested_path);
                    if nested.kind == ClassKind::CompanionObject {
                        let appended_range = appended_start..self.appended.len();
                        self.companion_statics(
                            CompanionContext {
                                companion: nested,
                                projected: &projected,
                                outer: loc,
                                index: index as u32,
                                path: &nested_path,
                                appended_range,
                            },
                            &mut members,
                        );
                    }
                    MemberItem::Nested(Arc::new(projected))
                }
                MemberItem::TypeAlias(alias) => hidden(alias.ast_id),
                other => other.clone(),
            };
            members.slots.push(slot);
        }
        if let Some((constructor, kotlin)) = implicit_private_constructor(class, loc) {
            members.append(MemberItem::Constructor(constructor), kotlin);
        }
        if let Some((constructor, kotlin)) = self.default_constructor(class, loc, &members) {
            members.append(MemberItem::Constructor(constructor), kotlin);
        }
        if class.kind == ClassKind::Object {
            members.append(
                MemberItem::Field(FieldItem {
                    ast_id: class.ast_id,
                    name: Name::new("INSTANCE"),
                    visibility: Visibility::Public,
                    modifiers: Modifiers::STATIC | Modifiers::FINAL,
                    type_ref: self.class_type(path),
                    annotations: Box::new([]),
                    has_initializer: true,
                }),
                KotlinDecl {
                    loc: loc.clone(),
                    member_index: None,
                },
            );
        }
        let mut projected = class.clone();
        projected.kind = match class.kind {
            ClassKind::Class if record => {
                projected.record_components = components;
                ClassKind::Record
            }
            ClassKind::Object | ClassKind::CompanionObject => ClassKind::Class,
            kind => kind,
        };
        if matches!(class.kind, ClassKind::Object | ClassKind::CompanionObject)
            || (class.kind == ClassKind::Class
                && !class.modifiers.contains(Modifiers::OPEN)
                && !class.modifiers.contains(Modifiers::ABSTRACT)
                && !class.modifiers.contains(Modifiers::SEALED))
        {
            projected.modifiers |= Modifiers::FINAL;
        }
        // A sealed class is abstract on the JVM.
        if class.kind == ClassKind::Class && class.modifiers.contains(Modifiers::SEALED) {
            projected.modifiers |= Modifiers::ABSTRACT;
        }
        // A Kotlin nested class is static on the JVM unless it is `inner`.
        if !loc.nesting.is_empty() && !class.modifiers.contains(Modifiers::INNER) {
            projected.modifiers |= Modifiers::STATIC;
        }
        if projected.visibility == Visibility::Internal {
            projected.visibility = Visibility::Public;
        }
        // On the JVM, a top-level Kotlin `private` declaration compiles to a
        // package-private class so same-package Java code can access it while
        // cross-package Java callers and nested `private` classes remain barred.
        if loc.nesting.is_empty() && projected.visibility == Visibility::Private {
            projected.visibility = Visibility::PackagePrivate;
        }
        projected.type_params = self.type_params(&class.type_params);
        // A class file names its superclass, `java.lang.Object` included;
        // only an interface's is left out. A Kotlin class with none written
        // extends `Any`, which is `Object` on the JVM, so Java finds
        // `getClass()` on junit's `InstancePerMethodKotlinTestCase.Companion`.
        projected.superclass = class
            .superclass
            .as_ref()
            .map(|t| self.map_type(t, Position::Reference, WildcardPolicy::Suppress))
            .filter(|t| !is_object(t))
            .or_else(|| {
                matches!(projected.kind, ClassKind::Class).then(|| TypeRef::Named {
                    qualifier: Box::new([Name::new("java"), Name::new("lang")]),
                    name: Name::new("Object"),
                    type_args: Box::new([]),
                    qualifier_args: Box::new([]),
                    nullable: Nullability::NotNull,
                })
            });
        projected.interfaces = class
            .interfaces
            .iter()
            .map(|t| self.map_type(t, Position::Reference, WildcardPolicy::Suppress))
            .collect();
        let base = members.slots.len() as u32;
        for (offset, (_, kotlin)) in members.appended.iter().enumerate() {
            self.appended.push(AppendedMember {
                class: loc.clone(),
                member_index: base + offset as u32,
                kotlin: kotlin.clone(),
            });
        }
        let mut all = members.slots;
        all.extend(members.appended.into_iter().map(|(member, _)| member));
        projected.members = all.into_boxed_slice();
        self.wildcards = saved_wildcards;
        self.class_scope.truncate(saved_scope_len);
        if let Some(saved) = saved_type_params {
            self.type_params = saved;
        } else {
            self.type_params.truncate(saved_tp_len);
        }
        projected
    }

    /// The static members a companion object puts on its outer class: the
    /// field holding it, its `const`, `@JvmField` and `lateinit` properties'
    /// fields, and a static copy of each `@JvmStatic` member.
    fn companion_statics(&mut self, ctx: CompanionContext<'_>, members: &mut Members) {
        let CompanionContext {
            companion,
            projected,
            outer,
            index,
            path,
            appended_range,
        } = ctx;
        let saved_wildcards = self.wildcards;
        let saved_scope = std::mem::replace(&mut self.class_scope, path.to_vec());
        let saved_type_params = std::mem::take(&mut self.type_params);
        self.wildcards = self.wildcards.apply(&companion.annotations);

        let companion_loc = outer.clone().nested(index);
        let mut overloads_by_member: FxHashMap<u32, Vec<usize>> = FxHashMap::default();
        for appended in &self.appended[appended_range] {
            #[cfg(feature = "test-utils")]
            COMPANION_APPENDED_SCANS.with(|count| count.set(count.get() + 1));
            if appended.class == companion_loc
                && appended.kotlin.loc == companion_loc
                && let Some(member_index) = appended.kotlin.member_index
            {
                overloads_by_member
                    .entry(member_index)
                    .or_default()
                    .push(appended.member_index as usize);
            }
        }
        let name = companion
            .name
            .clone()
            .unwrap_or_else(|| Name::new("Companion"));
        members.append(
            MemberItem::Field(FieldItem {
                ast_id: companion.ast_id,
                name,
                visibility: Visibility::Public,
                modifiers: Modifiers::STATIC | Modifiers::FINAL,
                type_ref: self.class_type(path),
                annotations: Box::new([]),
                has_initializer: true,
            }),
            KotlinDecl {
                loc: outer.clone(),
                member_index: Some(index),
            },
        );
        for (member_index, member) in companion.members.iter().enumerate() {
            let kotlin = KotlinDecl {
                loc: companion_loc.clone(),
                member_index: Some(member_index as u32),
            };
            match member {
                MemberItem::Property(p) => {
                    let resolved;
                    let p = match self.resolve_property_visibility(p, &companion_loc) {
                        Some(inherited) => {
                            resolved = inherited;
                            &resolved
                        }
                        None => p,
                    };
                    let names = self.property_names(p, Container::Companion);
                    let field_synthetic = jvm_names::property_field_has(p, "JvmSynthetic");
                    // kotlinc keeps a companion property's backing field on
                    // the outer class, private and static, so javac reports
                    // junit-style `Codec.INSTANCE` as inaccessible, not
                    // missing; a `const`, `@JvmField` or `lateinit` field is
                    // the named field below instead.
                    let backing = !field_synthetic
                        && !names.iter().any(|jvm| jvm.kind == JvmNameKind::Field)
                        && p.receiver_type.is_none()
                        && !p.has_delegate
                        && !p.modifiers.contains(Modifiers::ABSTRACT)
                        && (p.has_initializer || !p.has_getter);
                    if backing {
                        let mut field = self.field(p, p.name.as_str().into(), true);
                        if let MemberItem::Field(f) = &mut field {
                            f.visibility = Visibility::Private;
                        }
                        members.append(field, kotlin.clone());
                    }
                    for jvm in names {
                        match jvm.kind {
                            JvmNameKind::Field if jvm.is_static && !field_synthetic => {
                                members.append(self.field(p, jvm.name, true), kotlin.clone());
                            }
                            JvmNameKind::Getter
                                if jvm.is_static
                                    && !jvm_names::property_accessor_has(
                                        p,
                                        false,
                                        "JvmSynthetic",
                                    ) =>
                            {
                                members.append(
                                    MemberItem::Method(self.getter(p, jvm.name, true)),
                                    kotlin.clone(),
                                );
                            }
                            JvmNameKind::Setter
                                if jvm.is_static
                                    && !jvm_names::property_accessor_has(
                                        p,
                                        true,
                                        "JvmSynthetic",
                                    ) =>
                            {
                                members.append(
                                    MemberItem::Method(self.setter(p, jvm.name, true)),
                                    kotlin.clone(),
                                );
                            }
                            _ => {}
                        }
                    }
                }
                MemberItem::Method(f) if has_annotation(&f.annotations, "JvmStatic") => {
                    // The companion's own projection already holds the
                    // method (and any `@JvmOverloads` copies) with their JVM
                    // names and types; the outer class gets each static.
                    if let Some(MemberItem::Method(m)) = projected.members.get(member_index) {
                        let mut copy = m.clone();
                        copy.modifiers |= Modifiers::STATIC;
                        members.append(MemberItem::Method(copy), kotlin.clone());
                    }
                    if let Some(overload_indices) = overloads_by_member.get(&(member_index as u32))
                    {
                        for &idx in overload_indices {
                            if let Some(MemberItem::Method(m)) = projected.members.get(idx) {
                                let mut copy = m.clone();
                                copy.modifiers |= Modifiers::STATIC;
                                members.append(MemberItem::Method(copy), kotlin.clone());
                            }
                        }
                    }
                }
                _ => {}
            }
        }
        self.wildcards = saved_wildcards;
        self.class_scope = saved_scope;
        self.type_params = saved_type_params;
    }

    /// The facade class `name` holding `tree`'s top-level functions and
    /// properties, each static.
    pub(super) fn facade(&mut self, tree: &ItemTree, name: &str, loc: &ItemLoc) -> ClassItem {
        let mut members = Vec::new();
        let mut ast_id = None;
        for (index, item) in tree.items.iter().enumerate() {
            let kotlin = KotlinDecl {
                loc: ItemLoc::top_level(index as u32),
                member_index: None,
            };
            let before = members.len();
            match item {
                Item::Function(f) => {
                    ast_id.get_or_insert(f.ast_id);
                    let mut scratch = Members {
                        slots: Vec::new(),
                        appended: Vec::new(),
                    };
                    let slot = self.method(f, Container::TopLevel, false, &kotlin, &mut scratch);
                    members.push(slot);
                    members.extend(scratch.appended.into_iter().map(|(m, _)| m));
                }
                Item::Property(p) => {
                    ast_id.get_or_insert(p.ast_id);
                    let mut scratch = Members {
                        slots: Vec::new(),
                        appended: Vec::new(),
                    };
                    let slot = self.property(p, Container::TopLevel, false, &kotlin, &mut scratch);
                    members.push(slot);
                    members.extend(scratch.appended.into_iter().map(|(m, _)| m));
                }
                _ => continue,
            }
            for member_index in before..members.len() {
                self.appended.push(AppendedMember {
                    class: loc.clone(),
                    member_index: member_index as u32,
                    kotlin: kotlin.clone(),
                });
            }
        }
        ClassItem {
            ast_id: ast_id.unwrap_or(FileAstId(0)),
            name: Some(Name::new(name)),
            kind: ClassKind::Class,
            visibility: Visibility::Public,
            modifiers: Modifiers::FINAL,
            type_params: Box::new([]),
            superclass: None,
            interfaces: Box::new([]),
            delegates: Box::default(),
            permits: Box::new([]),
            record_components: Box::new([]),
            members: members.into_boxed_slice(),
            annotations: Box::new([]),
        }
    }
}
