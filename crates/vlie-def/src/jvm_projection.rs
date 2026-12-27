// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The JVM projection of a Kotlin source file (ADR-0417, ADR-0679): its
//! declarations as the Kotlin compiler's class files show them, which is how
//! Java reads them.
//!
//! The projected tree keeps the Kotlin file's items in their order and each
//! class member at its slot, so a source class has one `ItemLoc` in both
//! views and a method keeps its member index. What kotlinc adds, a setter, a
//! static copy, an overload or a static field, is appended after a class's
//! Kotlin members, and the file facade after the file's items; each appended
//! member records the Kotlin declaration it comes from. A slot whose Kotlin
//! member has no JVM member of its own, such as a companion's `@JvmField`,
//! which lives on the outer class, holds an initializer, which no name finds.

mod value_classes;

use std::sync::Arc;

use rustc_hash::{FxHashMap, FxHashSet};
use smol_str::SmolStr;
use vlie_salsa::{Db, SourceFile};

use crate::item_tree::{
    ClassItem, ClassKind, FieldItem, FileAstId, FunctionItem, InitializerItem, Item, ItemTree,
    MemberItem, Modifiers, Name, Nullability, ParamItem, PrimitiveType, PropertyItem, TypeParam,
    TypeRef, Visibility, WildcardBound,
};
use crate::jvm_names::{self, Container, JvmNameKind};
use crate::override_visibility::{Overriding, VisibilityPair};
use crate::{ImportItem, ItemLoc};

/// The Kotlin declaration a projected member comes from: the member at
/// `member_index` of the class at `loc`, or the top-level item at
/// `loc.top_level` when `member_index` is `None`.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct KotlinDecl {
    /// The Kotlin class holding it, or the top-level item itself.
    pub loc: ItemLoc,
    /// Its index among the class's members, `None` for a top-level item.
    pub member_index: Option<u32>,
}

/// A projected member that sits at no Kotlin slot, with the declaration it
/// comes from.
#[derive(Clone, Debug, PartialEq, Eq)]
struct AppendedMember {
    class: ItemLoc,
    member_index: u32,
    kotlin: KotlinDecl,
}

/// A Kotlin file's JVM projection: the projected tree and where each
/// appended member comes from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct JvmProjection {
    /// The file's declarations as Java sees them.
    pub tree: Arc<ItemTree>,
    /// Normalized module name of the owning Kotlin compilation, when known.
    pub module_name: Option<SmolStr>,
    appended: Box<[AppendedMember]>,
    names: FxHashMap<FileAstId, Vec<jvm_names::JvmName>>,
}

impl JvmProjection {
    /// JVM spellings computed while projecting this source declaration.
    pub fn member_names(&self, ast_id: FileAstId) -> Option<&[jvm_names::JvmName]> {
        self.names.get(&ast_id).map(Vec::as_slice)
    }

    /// The Kotlin declaration the member at `member_index` of the projected
    /// class at `class` comes from: the member at the same slot of the same
    /// class unless kotlinc added it.
    pub fn kotlin_decl(&self, class: &ItemLoc, member_index: u32) -> KotlinDecl {
        self.appended
            .binary_search_by(|a| (&a.class, a.member_index).cmp(&(class, member_index)))
            .ok()
            .map(|at| self.appended[at].kotlin.clone())
            .unwrap_or_else(|| KotlinDecl {
                loc: class.clone(),
                member_index: Some(member_index),
            })
    }
}

/// The JVM projection of the Kotlin file `file`; a Java file's is its own
/// tree, because Java declares what javac reads.
#[salsa::tracked(returns(ref))]
pub fn jvm_projection(db: &dyn Db, file: SourceFile) -> JvmProjection {
    let tree = crate::queries::item_tree(db, file);
    if !matches!(
        file.language(db),
        vlie_salsa::Language::Kotlin | vlie_salsa::Language::KotlinScript
    ) {
        return JvmProjection {
            tree: tree.clone(),
            module_name: None,
            appended: Box::new([]),
            names: FxHashMap::default(),
        };
    }
    let facade = crate::decl_queries::source_facade_name(db, file);
    let file_id = file.file_id(db);
    let inherited = |class: &ItemLoc, overriding: &Overriding<'_>| {
        crate::override_visibility::inherited_visibility(db, file_id, tree, class, overriding)
    };
    let options = vlie_salsa::kotlinc_options_of(db, file_id);
    let module = options.as_ref().and_then(|o| o.module_name.as_deref());
    project(
        tree,
        facade.as_deref(),
        &inherited,
        module,
        value_classes::ValueClasses::new(db, file),
    )
}

/// The independently inherited visibilities of the override given, a member
/// of the class at the location given.
type InheritedVisibility<'a> = &'a dyn Fn(&ItemLoc, &Overriding<'_>) -> VisibilityPair;

/// The projection of `tree`, a Kotlin file's item tree, whose facade class
/// is named `facade` when it has one, reading an override that writes no
/// visibility through `inherited`.
fn project(
    tree: &ItemTree,
    facade: Option<&str>,
    inherited: InheritedVisibility<'_>,
    module: Option<&str>,
    values: value_classes::ValueClasses<'_>,
) -> JvmProjection {
    let mut projector = Projector {
        module: module.map(jvm_names::normalize_module_name),
        inherited,
        types: TypeMapper::new(tree, values),
        package: tree
            .package
            .as_ref()
            .map(|p| p.segments().to_vec())
            .unwrap_or_default(),
        appended: Vec::new(),
        names: FxHashMap::default(),
    };
    let mut items: Vec<Item> = tree
        .items
        .iter()
        .enumerate()
        .map(|(index, item)| match item {
            Item::Class(class) => {
                let loc = ItemLoc::top_level(index as u32);
                let path = class.name.iter().cloned().collect::<Vec<_>>();
                Item::Class(Arc::new(projector.class(class, &loc, &path)))
            }
            other => other.clone(),
        })
        .collect();
    if let Some(name) = facade {
        let loc = ItemLoc::top_level(items.len() as u32);
        items.push(Item::Class(Arc::new(projector.facade(tree, name, &loc))));
    }
    JvmProjection {
        tree: Arc::new(ItemTree {
            file: tree.file,
            items: items.into_boxed_slice(),
            imports: tree.imports.clone(),
            package: tree.package.clone(),
            file_annotations: tree.file_annotations.clone(),
        }),
        module_name: projector.module,
        names: projector.names,
        appended: {
            let mut appended = projector.appended;
            appended.sort_by(|a, b| (&a.class, a.member_index).cmp(&(&b.class, b.member_index)));
            appended.into_boxed_slice()
        },
    }
}

struct Projector<'a> {
    module: Option<SmolStr>,
    names: FxHashMap<FileAstId, Vec<jvm_names::JvmName>>,
    inherited: InheritedVisibility<'a>,
    types: TypeMapper<'a>,
    package: Vec<Name>,
    appended: Vec<AppendedMember>,
}

/// The members a class projection builds: its slots, then what it appends,
/// each appended member with its Kotlin declaration.
struct Members {
    slots: Vec<MemberItem>,
    appended: Vec<(MemberItem, KotlinDecl)>,
}

impl Members {
    fn append(&mut self, member: MemberItem, kotlin: KotlinDecl) {
        self.appended.push((member, kotlin));
    }
}

impl Projector<'_> {
    /// The projection of `class`, the Kotlin class at `loc` whose class path
    /// is `path`.
    fn class(&mut self, class: &ClassItem, loc: &ItemLoc, path: &[Name]) -> ClassItem {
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
                    MemberItem::Constructor(c) => Some(self.params(&c.params)),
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
                    }
                    member
                }
                // An annotation class has no constructor Java can call.
                MemberItem::Constructor(c) if class.kind == ClassKind::AnnotationDecl => {
                    hidden(c.ast_id)
                }
                MemberItem::Constructor(c) => {
                    let mut c = c.clone();
                    let overloads = overload_params(&c.params, &c.annotations);
                    c.params = self.params(&c.params);
                    for params in overloads {
                        let mut copy = c.clone();
                        copy.params = self.params(&params);
                        members.append(MemberItem::Constructor(copy), kotlin.clone());
                    }
                    MemberItem::Constructor(c)
                }
                MemberItem::Nested(nested) => {
                    let mut nested_path = path.to_vec();
                    nested_path.extend(nested.name.iter().cloned());
                    let projected =
                        self.class(nested, &loc.clone().nested(index as u32), &nested_path);
                    if nested.kind == ClassKind::CompanionObject {
                        self.companion_statics(
                            nested,
                            &projected,
                            loc,
                            index as u32,
                            &nested_path,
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
        if matches!(class.kind, ClassKind::Object | ClassKind::CompanionObject) {
            projected.modifiers |= Modifiers::FINAL;
        }
        // A Kotlin nested class is static on the JVM unless it is `inner`.
        if !loc.nesting.is_empty() && !class.modifiers.contains(Modifiers::INNER) {
            projected.modifiers |= Modifiers::STATIC;
        }
        if projected.visibility == Visibility::Internal {
            projected.visibility = Visibility::Public;
        }
        projected.type_params = self.type_params(&class.type_params);
        // A class file names its superclass, `java.lang.Object` included;
        // only an interface's is left out. A Kotlin class with none written
        // extends `Any`, which is `Object` on the JVM, so Java finds
        // `getClass()` on junit's `InstancePerMethodKotlinTestCase.Companion`.
        projected.superclass = class
            .superclass
            .as_ref()
            .map(|t| self.types.map(t, Position::Reference))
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
            .map(|t| self.types.map(t, Position::Reference))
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
        projected
    }

    /// The static members a companion object puts on its outer class: the
    /// field holding it, its `const` and `@JvmField` properties' fields, and
    /// a static copy of each `@JvmStatic` member.
    fn companion_statics(
        &mut self,
        companion: &ClassItem,
        projected: &ClassItem,
        outer: &ItemLoc,
        index: u32,
        path: &[Name],
        members: &mut Members,
    ) {
        let companion_loc = outer.clone().nested(index);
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
                    let names = self.property_names(p, Container::Companion);
                    // kotlinc keeps a companion property's backing field on
                    // the outer class, private and static, so javac reports
                    // junit-style `Codec.INSTANCE` as inaccessible, not
                    // missing; a `const`, `@JvmField` or `lateinit` field is
                    // the named field below instead.
                    let backing = !names.iter().any(|jvm| jvm.kind == JvmNameKind::Field)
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
                            JvmNameKind::Field if jvm.is_static => {
                                members.append(self.field(p, jvm.name, true), kotlin.clone());
                            }
                            JvmNameKind::Getter if jvm.is_static => members.append(
                                MemberItem::Method(self.getter(p, jvm.name, true)),
                                kotlin.clone(),
                            ),
                            JvmNameKind::Setter if jvm.is_static => members.append(
                                MemberItem::Method(self.setter(p, jvm.name, true)),
                                kotlin.clone(),
                            ),
                            _ => {}
                        }
                    }
                }
                MemberItem::Method(f) if has_annotation(&f.annotations, "JvmStatic") => {
                    // The companion's own projection already holds the
                    // method with its JVM name and types; the outer class
                    // gets it static.
                    if let Some(MemberItem::Method(m)) = projected.members.get(member_index) {
                        let mut copy = m.clone();
                        copy.modifiers |= Modifiers::STATIC;
                        members.append(MemberItem::Method(copy), kotlin);
                    }
                }
                _ => {}
            }
        }
    }

    /// The facade class `name` holding `tree`'s top-level functions and
    /// properties, each static.
    fn facade(&mut self, tree: &ItemTree, name: &str, loc: &ItemLoc) -> ClassItem {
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

    /// The method a Kotlin function is in `container`, with an
    /// `@JvmOverloads` copy appended for each defaulted parameter dropped.
    fn method(
        &mut self,
        f: &FunctionItem,
        container: Container,
        in_interface: bool,
        kotlin: &KotlinDecl,
        members: &mut Members,
    ) -> MemberItem {
        if has_annotation(&f.annotations, "JvmSynthetic") {
            return hidden(f.ast_id);
        }
        let jvm = jvm_names::function(f, container).into_iter().next();
        let mut projected = f.clone();
        if let Some(jvm) = &jvm {
            // A companion's `@JvmStatic` member stays an instance method of
            // the companion; its static copy is the outer class's.
            if jvm.is_static && container != Container::Companion {
                projected.modifiers |= Modifiers::STATIC;
            }
        }
        let visibility = if f.modifiers.contains(Modifiers::INHERITED_VISIBILITY) {
            (self.inherited)(&kotlin.loc, &Overriding::of_function(f)).member
        } else {
            f.visibility
        };
        projected.visibility = jvm_visibility(visibility);
        if in_interface && !f.has_body {
            projected.modifiers |= Modifiers::ABSTRACT;
        }
        projected.type_params = self.type_params(&f.type_params);
        let receiver = f.receiver_type.as_ref().map(|r| ParamItem {
            name: Name::new(format!("$this${}", f.name)),
            type_ref: r.clone(),
            has_default: false,
            annotations: Box::new([]),
            modifiers: Modifiers::EMPTY,
        });
        projected.throws = f
            .annotations
            .iter()
            .filter(|a| a.simple_name_is("Throws"))
            .flat_map(|a| a.class_literal_args())
            .filter_map(|segments| {
                let (name, qualifier) = segments.split_last()?;
                Some(TypeRef::Named {
                    name: name.clone(),
                    qualifier: qualifier.into(),
                    type_args: Box::default(),
                    qualifier_args: Box::default(),
                    nullable: Nullability::NotNull,
                })
            })
            .collect();
        let written: Vec<ParamItem> = f
            .context_params
            .iter()
            .cloned()
            .chain(receiver)
            .chain(f.params.iter().cloned())
            .collect();
        if let Some(mut jvm) = jvm {
            self.mangle(
                &mut jvm,
                written.iter().map(|p| &p.type_ref),
                f.return_type
                    .as_ref()
                    .filter(|_| container != Container::TopLevel),
                jvm_names::internal_module_suffix(
                    self.module.as_deref(),
                    container,
                    visibility,
                    &f.annotations,
                ),
            );
            projected.name = Name::new(jvm.name.as_str());
            self.names.insert(f.ast_id, vec![jvm]);
        }
        let overloads = overload_params(&written, &f.annotations);
        projected.params = self.params(&written);
        projected.receiver_type = None;
        projected.context_params = Box::default();
        projected.return_type = match &f.return_type {
            Some(t) => Some(self.types.map(t, Position::Return)),
            None if f.has_expression_body => None,
            None => Some(TypeRef::Primitive(PrimitiveType::Void)),
        };
        // A `suspend` function takes a trailing `Continuation<? super R>`
        // and returns `Object`, the result or the suspension marker, as
        // micronaut's `KotlinInterceptedMethodImpl` calls one from Java.
        let suspend = f.modifiers.contains(Modifiers::SUSPEND);
        if suspend {
            projected.params = self.suspend_params(&projected.params, f);
            projected.return_type = Some(named(&["java", "lang"], "Object", Box::new([])));
        }
        for params in overloads {
            let mut copy = projected.clone();
            copy.params = self.params(&params);
            if suspend {
                copy.params = self.suspend_params(&copy.params, f);
            }
            members.append(MemberItem::Method(copy), kotlin.clone());
        }
        MemberItem::Method(projected)
    }

    /// `params` with the continuation a `suspend` function `f` takes last:
    /// `Continuation<? super R>` of `f`'s result as a reference type, `Unit`
    /// where it writes none, and any continuation where an expression body
    /// leaves it to inference.
    fn suspend_params(&self, params: &[ParamItem], f: &FunctionItem) -> Box<[ParamItem]> {
        let result = match &f.return_type {
            Some(t) => Some(self.types.map(t, Position::Reference)),
            None if f.has_expression_body => None,
            None => Some(named(&["kotlin"], "Unit", Box::new([]))),
        };
        let arg = TypeRef::Wildcard {
            bound: result.map(|r| (WildcardBound::Super, Box::new(r))),
        };
        let continuation = ParamItem {
            name: Name::new("$completion"),
            type_ref: named(&["kotlin", "coroutines"], "Continuation", Box::new([arg])),
            has_default: false,
            annotations: Box::new([]),
            modifiers: Modifiers::EMPTY,
        };
        params.iter().cloned().chain([continuation]).collect()
    }

    /// The slot member a Kotlin property is in `container`: its getter, or
    /// its field when Java reads the field, with its setter and its
    /// backing field appended. A companion's static field lives on the
    /// outer class, so its slot hides.
    fn property(
        &mut self,
        p: &PropertyItem,
        container: Container,
        in_interface: bool,
        kotlin: &KotlinDecl,
        members: &mut Members,
    ) -> MemberItem {
        // An override that writes no visibility has its overridden
        // property's, which its accessors take (ADR-0696).
        let inherited;
        let p = if p.modifiers.contains(Modifiers::OVERRIDE) {
            let pair = (self.inherited)(&kotlin.loc, &Overriding::of_property(p));
            inherited = PropertyItem {
                visibility: if p.modifiers.contains(Modifiers::INHERITED_VISIBILITY) {
                    pair.member
                } else {
                    p.visibility
                },
                setter_visibility: p.setter_visibility.or(pair.setter),
                ..p.clone()
            };
            &inherited
        } else {
            p
        };
        let names = self.property_names(p, container);
        self.names.insert(p.ast_id, names.clone());
        let mut slot = None;
        let mut field_named = false;
        for jvm in names {
            let member = match jvm.kind {
                JvmNameKind::Field => {
                    field_named = true;
                    if container == Container::Companion && jvm.is_static {
                        continue;
                    }
                    self.field(p, jvm.name, jvm.is_static)
                }
                JvmNameKind::Getter => MemberItem::Method(self.getter(
                    p,
                    jvm.name,
                    jvm.is_static && container != Container::Companion,
                )),
                JvmNameKind::Setter => MemberItem::Method(self.setter(
                    p,
                    jvm.name,
                    jvm.is_static && container != Container::Companion,
                )),
                _ => continue,
            };
            // An interface's accessor is abstract unless the property
            // writes its body, and never final.
            let member = match member {
                MemberItem::Method(mut accessor) if in_interface => {
                    let written = p
                        .accessors
                        .iter()
                        .any(|a| a.setter == (jvm.kind == JvmNameKind::Setter) && a.has_body);
                    accessor.modifiers = if written {
                        Modifiers::DEFAULT
                    } else {
                        Modifiers::ABSTRACT
                    };
                    MemberItem::Method(accessor)
                }
                other => other,
            };
            if slot.is_none() {
                slot = Some(member);
            } else {
                members.append(member, kotlin.clone());
            }
        }
        // The private field holding the value, which javac reports as
        // inaccessible when Java names the property.
        let backing = !field_named
            && !in_interface
            && container != Container::Companion
            && p.receiver_type.is_none()
            && !p.has_delegate
            && !p.modifiers.contains(Modifiers::ABSTRACT)
            && (p.has_initializer || !p.has_getter);
        if backing {
            let static_field = matches!(container, Container::TopLevel | Container::Object);
            let mut field = self.field(p, p.name.as_str().into(), static_field);
            if let MemberItem::Field(f) = &mut field {
                f.visibility = Visibility::Private;
            }
            if slot.is_none() {
                slot = Some(field);
            } else {
                members.append(field, kotlin.clone());
            }
        }
        slot.unwrap_or_else(|| hidden(p.ast_id))
    }

    fn field(&mut self, p: &PropertyItem, name: SmolStr, is_static: bool) -> MemberItem {
        let mut modifiers = Modifiers::EMPTY;
        if is_static || p.modifiers.contains(Modifiers::CONST) {
            modifiers |= Modifiers::STATIC;
        }
        if !p.is_var {
            modifiers |= Modifiers::FINAL;
        }
        if p.modifiers.contains(Modifiers::CONST) {
            modifiers |= Modifiers::CONST;
        }
        MemberItem::Field(FieldItem {
            ast_id: p.ast_id,
            name: Name::new(name),
            visibility: jvm_visibility(p.visibility),
            modifiers,
            type_ref: p
                .type_ref
                .as_ref()
                .map_or(TypeRef::Error, |t| self.types.map(t, Position::Top)),
            annotations: p.annotations.clone(),
            has_initializer: p.has_initializer,
        })
    }

    /// Kotlin hashes the unerased signature before appending the module
    /// suffix. An explicit JVM name replaces both transformations.
    fn mangle<'a>(
        &self,
        jvm: &mut jvm_names::JvmName,
        params: impl Iterator<Item = &'a TypeRef>,
        result: Option<&TypeRef>,
        module: Option<&str>,
    ) {
        if jvm.pinned {
            return;
        }
        let hash = self.types.value_classes.suffix(params, result);
        jvm_names::mangle(jvm, hash.as_deref(), module);
    }

    fn property_names(&self, p: &PropertyItem, container: Container) -> Vec<jvm_names::JvmName> {
        let mut names = jvm_names::property(p, container);
        for jvm in &mut names {
            let visibility = match jvm.kind {
                JvmNameKind::Getter => p.visibility,
                JvmNameKind::Setter => p.setter_visibility.unwrap_or(p.visibility),
                _ => continue,
            };
            let setter = jvm.kind == JvmNameKind::Setter;
            let params = p
                .context_params
                .iter()
                .map(|p| &p.type_ref)
                .chain(&p.receiver_type)
                .chain(p.type_ref.as_ref().filter(|_| setter));
            self.mangle(
                jvm,
                params,
                p.type_ref
                    .as_ref()
                    .filter(|_| !setter && container != Container::TopLevel),
                jvm_names::internal_module_suffix(
                    self.module.as_deref(),
                    container,
                    visibility,
                    &p.annotations,
                ),
            );
        }
        names
    }

    fn accessor_params(&self, p: &PropertyItem) -> Vec<ParamItem> {
        let mut params = p.context_params.to_vec();
        for param in &mut params {
            param.type_ref = self.types.map(&param.type_ref, Position::Top);
        }
        if let Some(receiver) = &p.receiver_type {
            params.push(ParamItem {
                name: Name::new(format!("$this${}", p.name)),
                type_ref: self.types.map(receiver, Position::Top),
                has_default: false,
                annotations: Box::default(),
                modifiers: Modifiers::EMPTY,
            });
        }
        params
    }

    fn getter(&mut self, p: &PropertyItem, name: SmolStr, is_static: bool) -> FunctionItem {
        FunctionItem {
            ast_id: p.ast_id,
            name: Name::new(name),
            visibility: jvm_visibility(p.visibility),
            modifiers: accessor_modifiers(p, is_static),
            type_params: self.type_params(&p.type_params),
            params: self.accessor_params(p).into_boxed_slice(),
            // A property whose type Kotlin infers has no type here, which
            // reads as unknown and never as `void`.
            return_type: Some(
                p.type_ref
                    .as_ref()
                    .map_or(TypeRef::Error, |t| self.types.map(t, Position::Top)),
            ),
            receiver_type: None,
            context_params: Box::new([]),
            annotations: p.annotations.clone(),
            has_body: false,
            has_expression_body: false,
            has_default_value: false,
            throws: Box::new([]),
        }
    }

    fn setter(&mut self, p: &PropertyItem, name: SmolStr, is_static: bool) -> FunctionItem {
        let param = ParamItem {
            name: Name::new("value"),
            type_ref: p
                .type_ref
                .as_ref()
                .map_or(TypeRef::Error, |t| self.types.map(t, Position::Top)),
            has_default: false,
            annotations: Box::new([]),
            modifiers: Modifiers::EMPTY,
        };
        FunctionItem {
            ast_id: p.ast_id,
            name: Name::new(name),
            visibility: jvm_visibility(p.setter_visibility.unwrap_or(p.visibility)),
            modifiers: accessor_modifiers(p, is_static),
            type_params: self.type_params(&p.type_params),
            params: self.accessor_params(p).into_iter().chain([param]).collect(),
            return_type: Some(TypeRef::Primitive(PrimitiveType::Void)),
            receiver_type: None,
            context_params: Box::new([]),
            annotations: p.annotations.clone(),
            has_body: false,
            has_expression_body: false,
            has_default_value: false,
            throws: Box::new([]),
        }
    }

    /// The element an annotation class's property `p` is: an abstract
    /// method of its name, with a default where the constructor parameter
    /// declaring it has one, or where a property the class body declares
    /// writes an initializer or a delegate.
    fn annotation_element(&mut self, p: &PropertyItem, class: &ClassItem) -> FunctionItem {
        let parameter = class
            .members
            .iter()
            .filter_map(|m| match m {
                MemberItem::Constructor(c) => Some(c),
                _ => None,
            })
            .flat_map(|c| c.params.iter())
            .find(|param| param.name == p.name);
        let has_default = match parameter {
            Some(parameter) => parameter.has_default,
            None => p.has_initializer || p.has_delegate,
        };
        let mut element = self.getter(p, SmolStr::new(p.name.as_str()), false);
        element.modifiers = Modifiers::ABSTRACT;
        element.has_default_value = has_default;
        element
    }

    fn params(&mut self, params: &[ParamItem]) -> Box<[ParamItem]> {
        params
            .iter()
            .map(|p| {
                let mut p = p.clone();
                let mapped = self.types.map(&p.type_ref, Position::Top);
                // A Kotlin `vararg xs: Int` writes the element type, and the
                // JVM parameter is the array `int...`, as Java declares one.
                p.type_ref = if p.modifiers.contains(Modifiers::VARARG) {
                    TypeRef::Array {
                        nullable: vlie_types::Nullability::Unknown,
                        element: Box::new(mapped),
                    }
                } else {
                    mapped
                };
                p.has_default = false;
                p
            })
            .collect()
    }

    fn type_params(&mut self, params: &[TypeParam]) -> Box<[TypeParam]> {
        params
            .iter()
            .map(|tp| {
                let mut tp = tp.clone();
                tp.bounds = tp
                    .bounds
                    .iter()
                    .map(|b| self.types.map(b, Position::Reference))
                    .filter(|b| !is_object(b))
                    .collect();
                tp
            })
            .collect()
    }

    /// The type a class path names, qualified by the file's package, so it
    /// resolves from any scope.
    fn class_type(&self, path: &[Name]) -> TypeRef {
        let mut qualifier: Vec<Name> = self.package.clone();
        let (name, outer) = path
            .split_last()
            .map_or((Name::new("Error"), &[][..]), |(n, o)| (n.clone(), o));
        qualifier.extend(outer.iter().cloned());
        TypeRef::Named {
            qualifier: qualifier.into_boxed_slice(),
            name,
            type_args: Box::new([]),
            qualifier_args: Box::new([]),
            nullable: Nullability::NotNull,
        }
    }
}

/// A slot member no name finds, for a Kotlin member with no JVM member of
/// its own at that place.
fn hidden(ast_id: FileAstId) -> MemberItem {
    MemberItem::Initializer(InitializerItem {
        ast_id,
        is_static: false,
    })
}

fn has_annotation(annotations: &[crate::Annotation], name: &str) -> bool {
    annotations.iter().any(|a| a.simple_name_is(name))
}

/// The parameter lists of the overloads `@JvmOverloads` adds, each with one
/// more trailing defaulted parameter dropped.
fn overload_params(params: &[ParamItem], annotations: &[crate::Annotation]) -> Vec<Vec<ParamItem>> {
    if !has_annotation(annotations, "JvmOverloads") {
        return Vec::new();
    }
    let mut lists = Vec::new();
    let mut kept: Vec<ParamItem> = params.to_vec();
    while let Some(position) = kept.iter().rposition(|p| p.has_default()) {
        kept.remove(position);
        lists.push(kept.clone());
    }
    lists
}

fn accessor_modifiers(p: &PropertyItem, is_static: bool) -> Modifiers {
    let mut modifiers = Modifiers::FINAL;
    if p.modifiers.contains(Modifiers::OPEN) || p.modifiers.contains(Modifiers::OVERRIDE) {
        modifiers = Modifiers::EMPTY;
    }
    if p.modifiers.contains(Modifiers::ABSTRACT) {
        modifiers = Modifiers::ABSTRACT;
    }
    if is_static {
        modifiers |= Modifiers::STATIC;
    }
    modifiers
}

/// A Kotlin visibility as the JVM writes it: `internal` is public.
fn jvm_visibility(visibility: Visibility) -> Visibility {
    match visibility {
        Visibility::Internal => Visibility::Public,
        other => other,
    }
}

/// The class `name` of `package` with `args`, as a projected type names it.
fn named(package: &[&str], name: &str, args: Box<[TypeRef]>) -> TypeRef {
    TypeRef::Named {
        qualifier: package.iter().map(|p| Name::new(*p)).collect(),
        name: Name::new(name),
        type_args: args,
        qualifier_args: Box::new([]),
        nullable: Nullability::NotNull,
    }
}

/// Whether `t` is `java.lang.Object`, which a projected supertype or bound
/// leaves implicit, as a class file does.
fn is_object(t: &TypeRef) -> bool {
    matches!(t, TypeRef::Named { qualifier, name, .. }
        if name.as_str() == "Object"
            && qualifier.iter().map(Name::as_str).eq(["java", "lang"]))
}

/// Where a type sits, which decides whether a Kotlin primitive is a JVM
/// primitive or its wrapper, and whether `Unit` is `void`.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum Position {
    /// A method's return type.
    Return,
    /// A field's or a parameter's type.
    Top,
    /// A type argument, a bound, a supertype or an array element, which the
    /// JVM holds only as a reference.
    Reference,
}

/// Maps the types one Kotlin file writes to the JVM types kotlinc writes.
struct TypeMapper<'a> {
    value_classes: value_classes::ValueClasses<'a>,
    /// The simple names the file's own classes and explicit imports bind,
    /// which shadow Kotlin's default imports.
    shadowed: FxHashSet<SmolStr>,
}

impl<'a> TypeMapper<'a> {
    fn new(tree: &ItemTree, value_classes: value_classes::ValueClasses<'a>) -> Self {
        let mut shadowed = FxHashSet::default();
        for item in tree.items.iter() {
            if let Item::Class(c) = item
                && let Some(name) = &c.name
            {
                shadowed.insert(SmolStr::new(name.as_str()));
            }
            if let Item::TypeAlias(a) = item {
                shadowed.insert(SmolStr::new(a.name.as_str()));
            }
        }
        for import in tree.imports.iter() {
            if let ImportItem::Named { path, alias, .. } = import {
                let bound = alias.as_ref().or(path.last());
                let target = path.iter().map(Name::as_str).collect::<Vec<_>>().join(".");
                if let Some(bound) = bound
                    && default_import(bound.as_str()) != Some(target.as_str())
                {
                    shadowed.insert(SmolStr::new(bound.as_str()));
                }
            }
        }
        TypeMapper {
            shadowed,
            value_classes,
        }
    }

    /// The Kotlin built-in `t` names, as a dotted name, when it names one.
    fn builtin(&self, qualifier: &[Name], name: &Name) -> Option<String> {
        if qualifier.is_empty() {
            if self.shadowed.contains(name.as_str()) {
                return None;
            }
            return default_import(name.as_str()).map(str::to_owned);
        }
        // `Map.Entry`, as the default import of `Map` names it.
        if let [outer] = qualifier
            && !self.shadowed.contains(outer.as_str())
            && let Some(outer) = default_import(outer.as_str())
        {
            let nested = format!("{outer}.{name}");
            return is_kotlin_name(&nested).then_some(nested);
        }
        let dotted = format!(
            "{}.{name}",
            qualifier
                .iter()
                .map(Name::as_str)
                .collect::<Vec<_>>()
                .join(".")
        );
        is_kotlin_name(&dotted).then_some(dotted)
    }

    fn argument(&self, arg: &TypeRef, owner: &str, index: usize) -> TypeRef {
        let TypeRef::Annotated {
            annotations, inner, ..
        } = arg
        else {
            return self.map(arg, Position::Reference);
        };
        let mapped = self.map(inner, Position::Reference);
        if has_annotation(annotations, "JvmSuppressWildcards")
            || !has_annotation(annotations, "JvmWildcard")
            || matches!(mapped, TypeRef::Wildcard { .. })
        {
            return mapped;
        }
        let variance = match (owner, index) {
            (
                "kotlin.collections.List"
                | "kotlin.collections.Set"
                | "kotlin.collections.Collection"
                | "kotlin.collections.Iterable"
                | "kotlin.collections.Iterator"
                | "kotlin.sequences.Sequence",
                0,
            )
            | ("kotlin.collections.Map", 1) => WildcardBound::Extends,
            ("kotlin.Comparable", 0) => WildcardBound::Super,
            _ => return mapped,
        };
        TypeRef::Wildcard {
            bound: Some((variance, Box::new(mapped))),
        }
    }

    fn map(&self, t: &TypeRef, position: Position) -> TypeRef {
        let unboxed = if position == Position::Reference {
            None
        } else {
            self.value_classes.unbox(t)
        };
        let t = unboxed.as_ref().unwrap_or(t);
        match t {
            TypeRef::Named {
                qualifier,
                name,
                type_args,
                qualifier_args,
                nullable,
            } => {
                let reference_args = |owner: &str| -> Box<[TypeRef]> {
                    type_args
                        .iter()
                        .enumerate()
                        .map(|(i, a)| self.argument(a, owner, i))
                        .collect()
                };
                let Some(kotlin) = self.builtin(qualifier, name) else {
                    return TypeRef::Named {
                        qualifier: qualifier.clone(),
                        name: name.clone(),
                        type_args: reference_args(""),
                        qualifier_args: qualifier_args.clone(),
                        nullable: *nullable,
                    };
                };
                if let Some(primitive) = kotlin_primitive(&kotlin) {
                    return if position != Position::Reference && *nullable != Nullability::Nullable
                    {
                        TypeRef::Primitive(primitive)
                    } else {
                        java_named(
                            &["java", "lang"],
                            primitive_wrapper(primitive),
                            Box::new([]),
                            *nullable,
                        )
                    };
                }
                if let Some(primitive) = primitive_array(&kotlin) {
                    return TypeRef::Array {
                        nullable: vlie_types::Nullability::Unknown,
                        element: Box::new(TypeRef::Primitive(primitive)),
                    };
                }
                match kotlin.as_str() {
                    "kotlin.Unit" if position == Position::Return => {
                        TypeRef::Primitive(PrimitiveType::Void)
                    }
                    "kotlin.Nothing" => {
                        java_named(&["java", "lang"], "Void", Box::new([]), *nullable)
                    }
                    "kotlin.Array" => match type_args.first() {
                        Some(element) => TypeRef::Array {
                            nullable: vlie_types::Nullability::Unknown,
                            element: Box::new(self.map(&unvaried(element), Position::Reference)),
                        },
                        None => TypeRef::Error,
                    },
                    _ => {
                        let mapped =
                            crate::jvm_mapped_name(&kotlin, vlie_common::TargetPlatform::Jvm);
                        let (package, class) = split_jvm_name(mapped);
                        java_named(&package, &class, reference_args(&kotlin), *nullable)
                    }
                }
            }
            TypeRef::Annotated { inner, .. } | TypeRef::DefinitelyNonNull(inner) => {
                self.map(inner, position)
            }
            TypeRef::Function {
                context,
                receiver,
                params,
                ret,
                nullable,
                ..
            } => {
                let args: Box<[TypeRef]> = context
                    .iter()
                    .chain(receiver.as_deref())
                    .chain(params.iter())
                    .chain(std::iter::once(ret.as_ref()))
                    .map(|part| self.map(part, Position::Reference))
                    .collect();
                let class = format!("Function{}", args.len() - 1);
                java_named(&["kotlin", "jvm", "functions"], &class, args, *nullable)
            }
            TypeRef::Array { element, nullable } => TypeRef::Array {
                nullable: *nullable,
                element: Box::new(self.map(element, Position::Reference)),
            },
            TypeRef::Wildcard { bound } => TypeRef::Wildcard {
                bound: bound
                    .as_ref()
                    .map(|(kind, b)| (*kind, Box::new(self.map(b, Position::Reference)))),
            },
            TypeRef::Intersection(parts) => TypeRef::Intersection(
                parts
                    .iter()
                    .map(|p| self.map(p, Position::Reference))
                    .collect(),
            ),
            other => other.clone(),
        }
    }
}

/// `t` without the use-site variance an `Array<out T>` writes, which the
/// JVM array type doesn't carry.
fn unvaried(t: &TypeRef) -> TypeRef {
    match t {
        TypeRef::Wildcard {
            bound: Some((_, inner)),
        } => inner.as_ref().clone(),
        other => other.clone(),
    }
}

fn java_named(
    package: &[&str],
    class: &str,
    type_args: Box<[TypeRef]>,
    nullable: Nullability,
) -> TypeRef {
    let mut segments: Vec<&str> = package.to_vec();
    let mut names = class.split('.');
    let last = names.next_back().unwrap_or(class);
    segments.extend(names);
    TypeRef::Named {
        qualifier: segments.into_iter().map(Name::new).collect(),
        name: Name::new(last),
        type_args,
        qualifier_args: Box::new([]),
        nullable,
    }
}

/// `java.util.Map.Entry` as its package and its class path.
fn split_jvm_name(mapped: &str) -> (Vec<&str>, String) {
    let segments: Vec<&str> = mapped.split('.').collect();
    let first_class = segments
        .iter()
        .position(|s| s.starts_with(|c: char| c.is_ascii_uppercase()))
        .unwrap_or(segments.len().saturating_sub(1));
    (
        segments[..first_class].to_vec(),
        segments[first_class..].join("."),
    )
}

/// The Kotlin type a simple name names through Kotlin's default imports.
pub(crate) fn default_import(name: &str) -> Option<&'static str> {
    Some(match name {
        "Any" => "kotlin.Any",
        "String" => "kotlin.String",
        "CharSequence" => "kotlin.CharSequence",
        "Comparable" => "kotlin.Comparable",
        "Number" => "kotlin.Number",
        "Throwable" => "kotlin.Throwable",
        "Annotation" => "kotlin.Annotation",
        "Unit" => "kotlin.Unit",
        "Nothing" => "kotlin.Nothing",
        "Array" => "kotlin.Array",
        "Boolean" => "kotlin.Boolean",
        "Byte" => "kotlin.Byte",
        "Short" => "kotlin.Short",
        "Int" => "kotlin.Int",
        "Long" => "kotlin.Long",
        "Float" => "kotlin.Float",
        "Double" => "kotlin.Double",
        "Char" => "kotlin.Char",
        "BooleanArray" => "kotlin.BooleanArray",
        "ByteArray" => "kotlin.ByteArray",
        "ShortArray" => "kotlin.ShortArray",
        "IntArray" => "kotlin.IntArray",
        "LongArray" => "kotlin.LongArray",
        "FloatArray" => "kotlin.FloatArray",
        "DoubleArray" => "kotlin.DoubleArray",
        "CharArray" => "kotlin.CharArray",
        "Iterable" => "kotlin.collections.Iterable",
        "MutableIterable" => "kotlin.collections.MutableIterable",
        "Collection" => "kotlin.collections.Collection",
        "MutableCollection" => "kotlin.collections.MutableCollection",
        "List" => "kotlin.collections.List",
        "MutableList" => "kotlin.collections.MutableList",
        "Set" => "kotlin.collections.Set",
        "MutableSet" => "kotlin.collections.MutableSet",
        "Map" => "kotlin.collections.Map",
        "MutableMap" => "kotlin.collections.MutableMap",
        "Iterator" => "kotlin.collections.Iterator",
        "MutableIterator" => "kotlin.collections.MutableIterator",
        "ListIterator" => "kotlin.collections.ListIterator",
        "MutableListIterator" => "kotlin.collections.MutableListIterator",
        _ => return None,
    })
}

/// Whether `dotted` is a Kotlin built-in the projection maps.
fn is_kotlin_name(dotted: &str) -> bool {
    kotlin_primitive(dotted).is_some()
        || primitive_array(dotted).is_some()
        || matches!(dotted, "kotlin.Unit" | "kotlin.Nothing" | "kotlin.Array")
        || crate::jvm_mapped_name(dotted, vlie_common::TargetPlatform::Jvm) != dotted
        || dotted == "kotlin.collections.MutableMap.MutableEntry"
}

/// The JVM primitive represented by a fully qualified Kotlin type name.
pub(crate) fn kotlin_primitive(name: &str) -> Option<PrimitiveType> {
    Some(match name {
        "kotlin.Boolean" => PrimitiveType::Boolean,
        "kotlin.Byte" => PrimitiveType::Byte,
        "kotlin.Short" => PrimitiveType::Short,
        "kotlin.Int" => PrimitiveType::Int,
        "kotlin.Long" => PrimitiveType::Long,
        "kotlin.Float" => PrimitiveType::Float,
        "kotlin.Double" => PrimitiveType::Double,
        "kotlin.Char" => PrimitiveType::Char,
        _ => return None,
    })
}

pub(crate) fn primitive_array(name: &str) -> Option<PrimitiveType> {
    Some(match name {
        "kotlin.BooleanArray" => PrimitiveType::Boolean,
        "kotlin.ByteArray" => PrimitiveType::Byte,
        "kotlin.ShortArray" => PrimitiveType::Short,
        "kotlin.IntArray" => PrimitiveType::Int,
        "kotlin.LongArray" => PrimitiveType::Long,
        "kotlin.FloatArray" => PrimitiveType::Float,
        "kotlin.DoubleArray" => PrimitiveType::Double,
        "kotlin.CharArray" => PrimitiveType::Char,
        _ => return None,
    })
}

pub(crate) fn primitive_wrapper(primitive: PrimitiveType) -> &'static str {
    match primitive {
        PrimitiveType::Boolean => "Boolean",
        PrimitiveType::Byte => "Byte",
        PrimitiveType::Short => "Short",
        PrimitiveType::Int => "Integer",
        PrimitiveType::Long => "Long",
        PrimitiveType::Float => "Float",
        PrimitiveType::Double => "Double",
        PrimitiveType::Char => "Character",
        PrimitiveType::Void => "Void",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use vlie_salsa::TestDb;

    fn projection(source: &str, facade: Option<&str>) -> JvmProjection {
        let mut db = TestDb::new();
        let (file, _) = db.add_kotlin(source);
        db.seal_workspace();
        project(
            crate::queries::item_tree(db.db(), file),
            facade,
            &|_, _| VisibilityPair {
                member: Visibility::Public,
                setter: None,
            },
            Some("main"),
            value_classes::ValueClasses::new(db.db(), file),
        )
    }

    fn class<'a>(tree: &'a ItemTree, name: &str) -> &'a ClassItem {
        tree.items
            .iter()
            .find_map(|item| match item {
                Item::Class(c) if c.name.as_ref().is_some_and(|n| n.as_str() == name) => Some(c),
                _ => None,
            })
            .unwrap()
    }

    #[test]
    fn internal_names_follow_the_owning_compilation() {
        use salsa::Setter;
        use std::collections::BTreeMap;
        use vlie_salsa::{Compilation, CompilationId, FileCompilations, KotlincOptions};

        let mut fixture = TestDb::new();
        let (file, file_id) = fixture.add_kotlin(
            r#"class Sample(internal var count: Int) {
                internal fun echo(): Int = count
                @PublishedApi internal fun api(): Int = 0
                @JvmName("named") internal fun renamed(): Int = 0
                var publicProperty: Int = 0
                    internal set
                @JvmField internal val field: Int = 0
            }
            open class Base {
                internal open fun read(): Int = 0
                internal open var size: Int = 0
                open var restricted: Int = 0
                    internal set
                open fun read(x: Int): Any = x
                internal open fun select(x: String): Int = 0
                open fun select(x: Int): Int = 0
                internal open fun String.ext(): Int = 0
                open fun Int.ext(): Int = 0
                context(x: String) internal open fun contextRead(): Int = 0
                context(x: Int) open fun contextRead(): Int = 0
            }
            open class Derived : Base() {
                override fun read(): Int = 1
                override fun read(x: Int): String = "x"
                override var size: Int = 1
                public override var restricted: Int = 1
                override fun select(x: Int): Int = x
                override fun select(x: String): Int = 0
                override fun Int.ext(): Int = 0
                override fun String.ext(): Int = 0
                context(x: Int) override fun contextRead(): Int = 0
                context(x: String) override fun contextRead(): Int = 0
            }
            class Leaf : Derived() {
                override var restricted: Int = 2
            }
            open class Reverse {
                open fun read(x: Int): Any = x
                internal open fun read(): Int = 0
                open fun select(x: Int): Int = 0
                internal open fun select(x: String): Int = 0
            }
            class ReverseDerived : Reverse() {
                override fun read(): Int = 1
                override fun read(x: Int): String = "x"
                override fun select(x: Int): Int = x
                override fun select(x: String): Int = 0
            }
            open class GenericBase<T> {
                open fun choose(x: Int): Int = 0
                internal open fun choose(x: T): Int = 0
            }
            class GenericDerived : GenericBase<Long>() {
                override fun choose(x: Long): Int = 0
                override fun choose(x: Int): Int = 0
            }
            interface Visible { fun shared(): Int }
            open class InternalBase { internal open fun shared(): Int = 0 }
            class PublicDerived : InternalBase(), Visible {
                override fun shared(): Int = 0
            }
            internal fun top(): Int = 0"#,
        );
        fixture.seal_workspace();
        let id = CompilationId {
            module: "core-project".into(),
            name: "main".into(),
        };
        let compilations = |module: &str| {
            BTreeMap::from([(
                id.clone(),
                Compilation {
                    kotlinc: Some(Arc::new(KotlincOptions::parse(&[format!(
                        "-module-name={module}"
                    )]))),
                    ..Default::default()
                },
            )])
        };
        let names = |db: &dyn Db| {
            let view = jvm_projection(db, file);
            member_names(class(&view.tree, "Sample"))
        };
        assert_eq!(jvm_projection(fixture.db(), file).module_name, None);
        let unknown = names(fixture.db());
        assert!(unknown.contains(&"echo()".to_owned()), "{unknown:?}");
        assert!(unknown.contains(&"getCount()".to_owned()));
        let table = FileCompilations::builder(
            BTreeMap::from([(file_id, id.clone())]),
            compilations("core-lib.é$foo"),
        )
        .new(fixture.db());
        fixture.db_mut().set_file_compilations(table);
        assert_eq!(
            jvm_projection(fixture.db(), file).module_name.as_deref(),
            Some("core_lib_é_foo")
        );
        let known = names(fixture.db());
        for name in [
            "echo$core_lib_é_foo()",
            "getCount$core_lib_é_foo()",
            "setCount$core_lib_é_foo()",
            "api()",
            "named()",
            "getPublicProperty()",
            "setPublicProperty$core_lib_é_foo()",
            "field",
        ] {
            assert!(
                known.contains(&name.to_owned()),
                "missing {name}: {known:?}"
            );
        }
        assert!(!known.contains(&"echo()".to_owned()));
        assert!(!known.contains(&"getCount()".to_owned()));
        assert!(!known.contains(&"field$core_lib_é_foo".to_owned()));
        let facade = jvm_projection(fixture.db(), file);
        let derived = member_names(class(&facade.tree, "Derived"));
        for name in [
            "read$core_lib_é_foo()",
            "getSize$core_lib_é_foo()",
            "setSize$core_lib_é_foo()",
        ] {
            assert!(
                derived.contains(&name.to_owned()),
                "missing {name}: {derived:?}"
            );
        }
        for owner in ["Derived", "ReverseDerived"] {
            let methods: Vec<_> = class(&facade.tree, owner)
                .members
                .iter()
                .filter_map(|member| match member {
                    MemberItem::Method(f)
                        if f.name.as_str().starts_with("read")
                            || f.name.as_str().starts_with("select") =>
                    {
                        Some((f.name.as_str(), f.params.len(), f.visibility))
                    }
                    _ => None,
                })
                .collect();
            assert_eq!(
                methods,
                [
                    ("read$core_lib_é_foo", 0, Visibility::Public),
                    ("read", 1, Visibility::Public),
                    ("select", 1, Visibility::Public),
                    ("select$core_lib_é_foo", 1, Visibility::Public)
                ],
                "{owner}"
            );
        }
        // A substituted supertype parameter identifies the internal overload;
        // a public declaration on another supertype path widens visibility.
        let generic = member_names(class(&facade.tree, "GenericDerived"));
        assert!(
            generic.contains(&"choose$core_lib_é_foo()".to_owned()),
            "{generic:?}"
        );
        assert!(generic.contains(&"choose()".to_owned()), "{generic:?}");
        let public = member_names(class(&facade.tree, "PublicDerived"));
        assert!(public.contains(&"shared()".to_owned()), "{public:?}");
        assert!(
            !public.contains(&"shared$core_lib_é_foo()".to_owned()),
            "{public:?}"
        );
        let extension_and_context: Vec<_> = class(&facade.tree, "Derived")
            .members
            .iter()
            .filter_map(|member| match member {
                MemberItem::Method(f)
                    if f.name.as_str().starts_with("ext")
                        || f.name.as_str().starts_with("contextRead") =>
                {
                    Some(f.name.as_str())
                }
                _ => None,
            })
            .collect();
        assert_eq!(
            extension_and_context,
            [
                "ext",
                "ext$core_lib_é_foo",
                "contextRead",
                "contextRead$core_lib_é_foo"
            ]
        );
        for owner in ["Derived", "Leaf"] {
            let members = member_names(class(&facade.tree, owner));
            assert!(
                members.contains(&"getRestricted()".to_owned()),
                "{members:?}"
            );
            assert!(
                members.contains(&"setRestricted$core_lib_é_foo()".to_owned()),
                "{members:?}"
            );
            assert!(
                !members.contains(&"setRestricted()".to_owned()),
                "{members:?}"
            );
        }
        assert!(facade.tree.items.iter().any(|item| matches!(item,
            Item::Class(c) if c.members.iter().any(|m| matches!(m,
                MemberItem::Method(f) if f.name.as_str() == "top")))));

        table
            .set_compilations(fixture.db_mut())
            .to(compilations("next"));
        let changed = names(fixture.db());
        assert!(changed.contains(&"echo$next()".to_owned()), "{changed:?}");
        assert!(!changed.contains(&"echo$core_lib_é_foo()".to_owned()));
    }

    #[test]
    fn result_mangling_and_unboxing_match_the_declaring_scope() {
        let mut fixture = TestDb::new();
        fixture.add_kotlin("package kotlin\n@JvmInline value class Result<T>(val value: T)");
        fixture.add_kotlin("package ids\nimport java.util.UUID\n@JvmInline value class Id(val value: @Label UUID)\n@JvmInline value class Boxed<T: UUID>(val value: T)");
        fixture.add_kotlin("package abi\n@JvmInline value class Count(val value: Int)");
        let (file, _) = fixture.add_kotlin(
            r#"package app
            import ids.Id
            import ids.Boxed
            import kotlin.Result
            import abi.Count
            class C {
                fun resumeWith(r: Result<String>) {}
                fun justReturn(): Result<String> = Result.success("")
                fun both(r: Result<String>): Result<String> = r
                fun boxed(r: Result<String>?): Result<String>? = r
                fun mixed(r: Result<String>, c: Count) {}
                fun id(a: @Label Id, b: Boxed<java.util.UUID>) {}
            }"#,
        );
        fixture.seal_workspace();
        let projection = jvm_projection(fixture.db(), file);
        let c = class(&projection.tree, "C");
        let method = |prefix: &str| {
            c.members
                .iter()
                .find_map(|member| match member {
                    MemberItem::Method(f) if f.name.as_str().starts_with(prefix) => Some(f),
                    _ => None,
                })
                .unwrap()
        };
        let resume = method("resumeWith");
        assert_eq!(resume.name.as_str(), "resumeWith");
        assert!(is_object(&resume.params[0].type_ref));
        // kotlinc 2.4.20 hashes the full signature when a result type or
        // another parameter triggers mangling.
        for name in [
            "justReturn-d1pmJ48",
            "both-bjn95JY",
            "boxed-COHhGOM",
            "mixed-8Mspy1Q",
            "id-zP_1Ybg",
        ] {
            assert_eq!(method(name.split_once('-').unwrap().0).name.as_str(), name);
        }
        let id = method("id-");
        for param in &id.params {
            assert!(
                matches!(&param.type_ref,TypeRef::Named { qualifier, name, .. } if name.as_str()=="UUID" && qualifier.iter().map(Name::as_str).eq(["java","util"]))
            );
        }
    }

    #[test]
    fn wildcard_annotations_follow_the_type_argument() {
        let view = projection(
            "class Sample { fun words(x: List<@JvmWildcard String>): List<@JvmSuppressWildcards String> = x }",
            None,
        );
        let sample = class(&view.tree, "Sample");
        let MemberItem::Method(f) = &sample.members[0] else {
            panic!("words")
        };
        let TypeRef::Named { type_args, .. } = &f.params[0].type_ref else {
            panic!("list")
        };
        assert!(matches!(
            type_args[0],
            TypeRef::Wildcard {
                bound: Some((WildcardBound::Extends, _))
            }
        ));
        let Some(TypeRef::Named { type_args, .. }) = &f.return_type else {
            panic!("list")
        };
        assert!(matches!(type_args[0], TypeRef::Named { .. }));
    }

    #[test]
    fn record_components_have_java_accessors() {
        let view = projection("@JvmRecord data class Point(val x: Int, val y: Int)", None);
        let point = class(&view.tree, "Point");
        assert_eq!(point.kind, ClassKind::Record);
        assert_eq!(point.record_components.len(), 2);
        for component in &point.record_components {
            assert!(point.members.iter().any(|m| matches!(m, MemberItem::Method(f) if f.name == component.name && f.return_type.as_ref() == Some(&component.type_ref))));
        }
    }

    #[test]
    fn projected_value_classes_follow_imports_and_nesting() {
        let mut db = TestDb::new();
        db.add_kotlin(
            "package units\nclass Types { @JvmInline value class Count(val value: Int) }",
        );
        let (file, _) = db.add_kotlin("package users\nimport units.Types\nclass Use { fun echo(n: Types.Count): Types.Count = n }");
        db.seal_workspace();
        let view = jvm_projection(db.db(), file);
        let user = class(&view.tree, "Use");
        assert!(user.members.iter().any(|m| matches!(m, MemberItem::Method(f) if f.name.as_str().starts_with("echo-") && matches!(f.params[0].type_ref, TypeRef::Primitive(_)))));
    }

    #[test]
    fn value_class_mangling_precedes_the_module_suffix() {
        let view = projection(
            r#"package abi
            @JvmInline value class Count(val value: Int)
            class Sample {
                internal fun echo(a: Count): Count = a
                internal val count: Count get() = Count(42)
                internal suspend fun load(id: Int): String = id.toString()
                @Throws(java.io.IOException::class) fun read() {}
                @get:JvmName("span") val String.width: Int get() = length
                @JvmSynthetic fun hidden() {}
            }"#,
            None,
        );
        let sample = class(&view.tree, "Sample");
        let methods: Vec<_> = sample
            .members
            .iter()
            .filter_map(|m| match m {
                MemberItem::Method(f) => Some(f),
                _ => None,
            })
            .collect();
        assert_eq!(
            methods.iter().map(|m| m.name.as_str()).collect::<Vec<_>>(),
            [
                "echo-h3iq5v4$main",
                "getCount-Qq0-j3A$main",
                "load$main",
                "read",
                "span"
            ]
        );
        assert!(matches!(
            &methods[2].params[1].type_ref,
            TypeRef::Named { name, .. } if name.as_str() == "Continuation"
        ));
        assert!(matches!(
            &*methods[3].throws,
            [TypeRef::Named { name, .. }] if name.as_str() == "IOException"
        ));
        assert!(matches!(
            &methods[4].params[0].type_ref,
            TypeRef::Named { name, .. } if name.as_str() == "String"
        ));
    }

    #[test]
    fn value_class_abi_matches_kotlinc() {
        let view = projection(
            "package abi\n@JvmInline value class Count(val value: Int)\nclass Sample { fun echo(a: Count): Count = a\n fun two(i: Int, a: Count): Int = i }\nfun top(a: Count): Count = a",
            Some("AbiKt"),
        );
        let sample = class(&view.tree, "Sample");
        let names = member_names(sample);
        assert!(names.contains(&"echo-h3iq5v4()".to_owned()), "{names:?}");
        assert!(names.contains(&"two-x3IhwSU()".to_owned()));
        assert!(member_names(class(&view.tree, "AbiKt")).contains(&"top-u9jEuYI()".to_owned()));
        let MemberItem::Method(f) = &sample.members[0] else {
            panic!("echo")
        };
        assert_eq!(f.params[0].type_ref, TypeRef::Primitive(PrimitiveType::Int));
        assert_eq!(f.return_type, Some(TypeRef::Primitive(PrimitiveType::Int)));
    }

    fn member_names(class: &ClassItem) -> Vec<String> {
        class
            .members
            .iter()
            .filter_map(|m| match m {
                MemberItem::Method(f) => Some(format!("{}()", f.name)),
                MemberItem::Field(f) => Some(f.name.to_string()),
                MemberItem::Nested(c) => c.name.as_ref().map(|n| format!("class {n}")),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn a_companion_puts_its_statics_on_the_outer_class() {
        let p = projection(
            "class Outer { companion object { @JvmField val NAME = \"n\"; const val LIMIT = 2; \
             @JvmStatic fun make(): Outer = Outer(); fun plain(): Int = 1 } }\n",
            None,
        );
        let outer = class(&p.tree, "Outer");
        assert_eq!(
            member_names(outer),
            ["class Companion", "Companion", "NAME", "LIMIT", "make()"]
        );
        let MemberItem::Nested(companion) = &outer.members[0] else {
            panic!("expected the companion");
        };
        assert_eq!(member_names(companion), ["make()", "plain()"]);
        // The outer class's `NAME` comes from the companion's first member.
        assert_eq!(
            p.kotlin_decl(&ItemLoc::top_level(0), 2),
            KotlinDecl {
                loc: ItemLoc::top_level(0).nested(0),
                member_index: Some(0),
            }
        );
    }

    #[test]
    fn a_property_is_its_accessors_and_a_private_field() {
        let p = projection(
            "class Box(var name: String) { val isOpen: Boolean = true }\n",
            None,
        );
        let names = member_names(class(&p.tree, "Box"));
        assert!(names.contains(&"isOpen()".to_owned()), "{names:?}");
        assert!(names.contains(&"isOpen".to_owned()), "{names:?}");
    }

    #[test]
    fn an_object_has_its_instance() {
        let p = projection("object Registry { @JvmStatic fun make() = 1 }\n", None);
        let registry = class(&p.tree, "Registry");
        assert_eq!(member_names(registry), ["make()", "INSTANCE"]);
        let MemberItem::Method(make) = &registry.members[0] else {
            panic!("expected a method");
        };
        assert!(make.modifiers.contains(Modifiers::STATIC));
    }

    #[test]
    fn the_facade_holds_the_top_level_members_with_jvm_types() {
        let p = projection(
            "@JvmOverloads fun pad(s: String, w: Int = 1): String = s\nval limit: Int = 3\n",
            Some("UtilKt"),
        );
        let facade = class(&p.tree, "UtilKt");
        assert_eq!(
            member_names(facade),
            ["pad()", "pad()", "getLimit()", "limit"]
        );
        let MemberItem::Method(get_limit) = &facade.members[2] else {
            panic!("expected the getter");
        };
        assert_eq!(
            get_limit.return_type,
            Some(TypeRef::Primitive(PrimitiveType::Int))
        );
        assert!(get_limit.modifiers.contains(Modifiers::STATIC));
    }
}
