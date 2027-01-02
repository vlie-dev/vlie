// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Class, companion-object static forwarding, and file-facade JVM projection.

use std::ops::Range;
use std::sync::Arc;

use rustc_hash::FxHashMap;
use smol_str::SmolStr;

use vlie_declaration_types::ItemLoc;
use vlie_item_tree::item_tree::{
    ClassItem, ClassKind, FieldItem, FileAstId, FunctionItem, Item, ItemTree, MemberItem,
    Modifiers, Name, Nullability, PropertyItem, TypeRef, Visibility,
};
use vlie_item_tree::jvm_names::{self, Container, JvmNameKind};

use super::members::{
    Site, has_annotation, hidden, is_interface, is_synthetic, jvm_visibility, overload_params,
    private_constructor, with_primary_defaults, without_final,
};
use super::properties::{accessor_is_synthetic, field_is_synthetic, has_backing_field};
use super::types::{Position, is_object};
use super::wildcards::WildcardPolicy;
use super::{AppendedMember, KotlinDecl, Members, Projector};

struct CompanionContext<'a> {
    companion: &'a ClassItem,
    projected: &'a ClassItem,
    /// Whether the class around the companion is an interface.
    in_interface: bool,
    outer: &'a ItemLoc,
    index: u32,
    path: &'a [Name],
    /// What the companion's own projection appended, in `Projector::appended`.
    own_appended: Range<usize>,
}

impl Projector<'_> {
    /// The projection of `class`, the Kotlin class at `loc` whose class path
    /// is `path`, in a class of the kind `outer` unless it is top-level, with the
    /// range of `self.appended` that holds the members appended to this class
    /// itself, its nested classes' left out.
    pub(super) fn class(
        &mut self,
        class: &ClassItem,
        outer: Option<ClassKind>,
        loc: &ItemLoc,
        path: &[Name],
    ) -> (ClassItem, Range<usize>) {
        let saved_wildcards = self.wildcards;
        let saved_scope_len = self.class_scope.len();
        let inherits_outer_tp =
            loc.nesting.is_empty() || class.modifiers.contains(Modifiers::INNER);
        let saved_type_params = (!inherits_outer_tp).then(|| std::mem::take(&mut self.type_params));
        let saved_tp_len = self.type_params.len();
        self.wildcards = WildcardPolicy::written(&class.annotations).or(self.wildcards);
        self.class_scope = path.to_vec();
        self.type_params.extend(class.type_params.iter().cloned());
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
        let site = Site {
            container: match class.kind {
                ClassKind::Object => Container::Object,
                ClassKind::CompanionObject => Container::Companion,
                _ => Container::Class,
            },
            class: Some(class),
            fields_on_outer: class.kind == ClassKind::CompanionObject
                && !outer.is_some_and(is_interface),
        };
        let parameter_policy = self.wildcards.unwrap_or(WildcardPolicy::Parameter);
        let record =
            class.kind == ClassKind::Class && has_annotation(&class.annotations, "JvmRecord");
        let components = if record {
            class
                .members
                .iter()
                .find_map(|m| match m {
                    MemberItem::Constructor(c) if c.modifiers.contains(Modifiers::PRIMARY) => Some(
                        self.params(&c.params, self.wildcards.unwrap_or(WildcardPolicy::Return)),
                    ),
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
                MemberItem::Method(f) => self.method(f, site, &kotlin, &mut members),
                // An annotation class's parameter is an element, a method
                // named as the property, as `@Ann(value = "x")` names it.
                MemberItem::Property(p) if class.kind == ClassKind::AnnotationDecl => {
                    MemberItem::Method(self.annotation_element(p, class, loc))
                }
                MemberItem::Property(p) => {
                    let mut member = self.property(p, site, &kotlin, &mut members);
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
                // An annotation class has no constructor, and one that is
                // deprecated as hidden is there for compiled callers only.
                MemberItem::Constructor(c)
                    if class.kind == ClassKind::AnnotationDecl || is_synthetic(&c.annotations) =>
                {
                    hidden(c.ast_id)
                }
                MemberItem::Constructor(c) => {
                    let mut c = c.clone();
                    let overloads = overload_params(&c.params, &c.annotations);
                    let written = std::mem::take(&mut c.params);
                    c.throws = self.throws_of(&c.annotations);
                    for params in overloads {
                        let mut copy = c.clone();
                        copy.visibility = self.constructor_visibility(class, &copy, &params);
                        copy.params = self.params(&params, parameter_policy);
                        members.append(MemberItem::Constructor(copy), kotlin.clone());
                    }
                    c.visibility = self.constructor_visibility(class, &c, &written);
                    c.params = self.params(&written, parameter_policy);
                    MemberItem::Constructor(c)
                }
                MemberItem::Nested(nested) => {
                    let mut nested_path = path.to_vec();
                    if let Some(name) = &nested.name {
                        nested_path.push(name.clone());
                    } else if nested.kind == ClassKind::CompanionObject {
                        nested_path.push(Name::new("Companion"));
                    }
                    let nested_loc = loc.clone().nested(index as u32);
                    let (projected, own_appended) =
                        self.class(nested, Some(class.kind), &nested_loc, &nested_path);
                    if nested.kind == ClassKind::CompanionObject {
                        self.companion_statics(
                            CompanionContext {
                                companion: nested,
                                projected: &projected,
                                in_interface: is_interface(class.kind),
                                outer: loc,
                                index: index as u32,
                                path: &nested_path,
                                own_appended,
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
        if let Some((constructor, kotlin)) = self.default_constructor(class, loc, &members) {
            members.append(MemberItem::Constructor(constructor), kotlin);
        }
        if let Some((constructor, kotlin)) = private_constructor(class, loc, &members) {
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
        self.in_header = true;
        projected.type_params = self.type_params(&class.type_params);
        // A class file names its superclass, `java.lang.Object` included;
        // only an interface's is left out. A Kotlin class with none written
        // extends `Any`, which is `Object` on the JVM, so Java finds
        // `getClass()` on junit's `InstancePerMethodKotlinTestCase.Companion`.
        projected.superclass = class
            .superclass
            .as_ref()
            .map(|t| self.map_type(t, Position::Reference, WildcardPolicy::Supertype))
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
            .map(|t| self.map_type(t, Position::Reference, WildcardPolicy::Supertype))
            .collect();
        self.in_header = false;
        let base = members.slots.len() as u32;
        let own_start = self.appended.len();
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
        (projected, own_start..self.appended.len())
    }

    /// The static members a companion object puts on its outer class: the
    /// field holding it, its `const`, `@JvmField` and `lateinit` properties'
    /// fields, and a static copy of each `@JvmStatic` member.
    fn companion_statics(&mut self, ctx: CompanionContext<'_>, members: &mut Members) {
        let CompanionContext {
            companion,
            projected,
            in_interface,
            outer,
            index,
            path,
            own_appended,
        } = ctx;
        let saved_wildcards = self.wildcards;
        let saved_scope = std::mem::replace(&mut self.class_scope, path.to_vec());
        let saved_type_params = std::mem::take(&mut self.type_params);
        self.wildcards = WildcardPolicy::written(&companion.annotations).or(self.wildcards);

        let companion_loc = outer.clone().nested(index);
        let mut overloads_by_member: FxHashMap<u32, Vec<usize>> = FxHashMap::default();
        for appended in &self.appended[own_appended] {
            if appended.kotlin.loc == companion_loc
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
        // An interface's fields are public, so the field of a private
        // companion is one only kotlinc's own code reads.
        if !in_interface || companion.visibility != Visibility::Private {
            members.append(
                MemberItem::Field(FieldItem {
                    ast_id: companion.ast_id,
                    name,
                    visibility: jvm_visibility(companion.visibility),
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
        }
        // No method of an interface is final.
        let forwarded = |mut method: FunctionItem| {
            method.modifiers |= Modifiers::STATIC;
            if in_interface {
                method.modifiers = without_final(method.modifiers);
            }
            MemberItem::Method(method)
        };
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
                    // An interface has the fields that are public constants or
                    // that `@JvmField` puts there; the others stay on the
                    // companion's own class.
                    let fields_here = !in_interface
                        || jvm_names::property_field_has(p, "JvmField")
                        || (p.modifiers.contains(Modifiers::CONST)
                            && p.visibility != Visibility::Private);
                    let names = self.property_names(p, Container::Companion);
                    // kotlinc keeps a companion property's backing field on
                    // the outer class, private and static, so javac reports
                    // junit-style `Codec.INSTANCE` as inaccessible, not
                    // missing; a `const`, `@JvmField` or `lateinit` field is
                    // the named field below instead.
                    if fields_here && has_backing_field(p, &names) {
                        members.append(self.backing_field(p, true), kotlin.clone());
                    }
                    for jvm in names.into_iter().filter(|jvm| jvm.is_static) {
                        let member = match jvm.kind {
                            JvmNameKind::Field if fields_here && !field_is_synthetic(p) => {
                                self.field(p, jvm.name, true)
                            }
                            JvmNameKind::Getter if !accessor_is_synthetic(p, false) => {
                                forwarded(self.getter(p, jvm.name, true, &kotlin.loc))
                            }
                            JvmNameKind::Setter if !accessor_is_synthetic(p, true) => {
                                forwarded(self.setter(p, jvm.name, true))
                            }
                            _ => continue,
                        };
                        members.append(member, kotlin.clone());
                    }
                }
                MemberItem::Method(f) if has_annotation(&f.annotations, "JvmStatic") => {
                    // The companion's own projection already holds the
                    // method (and any `@JvmOverloads` copies) with their JVM
                    // names and types; the outer class gets each static.
                    let copies = overloads_by_member.get(&(member_index as u32));
                    for index in [member_index]
                        .into_iter()
                        .chain(copies.into_iter().flatten().copied())
                    {
                        if let Some(MemberItem::Method(m)) = projected.members.get(index) {
                            members.append(forwarded(m.clone()), kotlin.clone());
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
        let site = Site {
            container: Container::TopLevel,
            class: None,
            fields_on_outer: false,
        };
        // javac sees no synthetic class, and so none of its members.
        let synthetic = has_annotation(&tree.file_annotations, "JvmSynthetic");
        for (index, item) in tree.items.iter().enumerate() {
            let kotlin = KotlinDecl {
                loc: ItemLoc::top_level(index as u32),
                member_index: None,
            };
            let before = members.len();
            match item {
                Item::Function(FunctionItem { ast_id: id, .. })
                | Item::Property(PropertyItem { ast_id: id, .. })
                    if synthetic =>
                {
                    ast_id.get_or_insert(*id);
                    members.push(hidden(*id));
                }
                Item::Function(f) => {
                    ast_id.get_or_insert(f.ast_id);
                    let mut scratch = Members {
                        slots: Vec::new(),
                        appended: Vec::new(),
                    };
                    let slot = self.method(f, site, &kotlin, &mut scratch);
                    members.push(slot);
                    members.extend(scratch.appended.into_iter().map(|(m, _)| m));
                }
                Item::Property(p) => {
                    ast_id.get_or_insert(p.ast_id);
                    let mut scratch = Members {
                        slots: Vec::new(),
                        appended: Vec::new(),
                    };
                    let slot = self.property(p, site, &kotlin, &mut scratch);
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
