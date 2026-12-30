// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The JVM projection of a Kotlin source file (ADR-0417, ADR-0679): its
//! declarations as the Kotlin compiler's class files show them, which is how
//! Java reads them.
//!
//! The projected tree keeps the Kotlin file's items in their order and each
//! class member at its slot, so a source class has one `ItemLoc` in both
//! views and a method keeps its member index. What kotlinc adds, a setter, a
//! static copy, an overload, a constructor or a static field, is appended
//! after a class's Kotlin members, and the file facade after the file's items;
//! each appended member records the Kotlin declaration it comes from. A slot whose Kotlin
//! member has no JVM member of its own, such as a companion's `@JvmField`,
//! which lives on the outer class, holds an initializer, which no name finds.

mod value_classes;
mod wildcards;

use wildcards::{MappingScope, WildcardPolicy, builtin_variance, jvm_suppress_wildcards};

use std::sync::Arc;

use rustc_hash::{FxHashMap, FxHashSet};
use smol_str::SmolStr;
use vlie_salsa::{Db, SourceFile};

use crate::decl_provider::DeclKind;
use crate::item_tree::{
    ClassItem, ClassKind, ConstructorItem, FieldItem, FileAstId, FunctionItem, InitializerItem,
    Item, ItemTree, MemberItem, Modifiers, Name, Nullability, ParamItem, PrimitiveType,
    PropertyItem, TypeParam, TypeRef, Visibility, WildcardBound,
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
    if !matches!(
        file.language(db),
        vlie_salsa::Language::Kotlin | vlie_salsa::Language::KotlinScript
    ) {
        return JvmProjection {
            tree: crate::queries::item_tree(db, file).clone(),
            module_name: None,
            appended: Box::new([]),
            names: FxHashMap::default(),
        };
    }
    let tree = crate::extensions::source_declarations(db, file);
    let facade = crate::decl_queries::source_facade_name(db, file);
    let file_id = file.file_id(db);
    let inherited = |class: &ItemLoc, overriding: &Overriding<'_>| {
        crate::override_visibility::inherited_visibility(db, file_id, tree, class, overriding)
    };
    let expected =
        |class: FileAstId| crate::expect_actual::expected_constructor_defaults(db, file_id, class);
    let options = vlie_salsa::kotlinc_options_of(db, file_id);
    let module = options.as_ref().and_then(|o| o.module_name.as_deref());
    project(
        tree,
        facade.as_deref(),
        &inherited,
        &expected,
        module,
        value_classes::ValueClasses::new(db, file),
    )
}

/// The independently inherited visibilities of the override given, a member
/// of the class at the location given.
type InheritedVisibility<'a> = &'a dyn Fn(&ItemLoc, &Overriding<'_>) -> VisibilityPair;

/// Which primary constructor parameters of the `actual` class given its
/// `expect` class gives a default.
type ExpectedDefaults<'a> = &'a dyn Fn(FileAstId) -> Option<Vec<bool>>;

/// The projection of `tree`, a Kotlin file's item tree, whose facade class
/// is named `facade` when it has one, reading an override that writes no
/// visibility through `inherited`.
fn project(
    tree: &ItemTree,
    facade: Option<&str>,
    inherited: InheritedVisibility<'_>,
    expected: ExpectedDefaults<'_>,
    module: Option<&str>,
    values: value_classes::ValueClasses<'_>,
) -> JvmProjection {
    let file_wildcards = WildcardPolicy::Default.apply(&tree.file_annotations);
    let mut projector = Projector {
        module: module.map(jvm_names::normalize_module_name),
        inherited,
        expected,
        types: TypeMapper::new(tree, values),
        package: tree
            .package
            .as_ref()
            .map(|p| p.segments().to_vec())
            .unwrap_or_default(),
        appended: Vec::new(),
        names: FxHashMap::default(),
        wildcards: file_wildcards,
        class_scope: Vec::new(),
        type_params: Vec::new(),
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
    expected: ExpectedDefaults<'a>,
    types: TypeMapper<'a>,
    package: Vec<Name>,
    appended: Vec<AppendedMember>,
    wildcards: WildcardPolicy,
    class_scope: Vec<Name>,
    type_params: Vec<Name>,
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
        let saved_wildcards = self.wildcards;
        let saved_scope_len = self.class_scope.len();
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
                    MemberItem::Constructor(c) => {
                        let policy = self.wildcards.apply(&c.annotations);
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
                    // A sealed class's constructors are private on the JVM.
                    c.visibility = if class.modifiers.contains(Modifiers::SEALED) {
                        Visibility::Private
                    } else {
                        jvm_visibility(c.visibility)
                    };
                    let ctor_policy = self.wildcards.apply(&c.annotations);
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
        if let Some((constructor, kotlin)) = implicit_sealed_constructor(class, loc) {
            members.append(MemberItem::Constructor(constructor), kotlin);
        }
        if let Some((constructor, kotlin)) = default_constructor(class, loc, &members) {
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
        if matches!(class.kind, ClassKind::Object | ClassKind::CompanionObject) {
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
        self.type_params.truncate(saved_tp_len);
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
        let saved_tp_len = self.type_params.len();
        self.type_params
            .extend(f.type_params.iter().map(|tp| tp.name.clone()));
        let method_policy = self.wildcards.apply(&f.annotations);
        let return_policy = method_policy.for_return_or_field();
        let overloads = overload_params(&written, &f.annotations);
        projected.params = self.params(&written, method_policy);
        projected.receiver_type = None;
        projected.context_params = Box::default();
        projected.return_type = match &f.return_type {
            Some(t) => Some(self.map_type(t, Position::Return, return_policy)),
            None if f.has_expression_body => None,
            None => Some(TypeRef::Primitive(PrimitiveType::Void)),
        };
        // A `suspend` function takes a trailing continuation of its result
        // and returns `Object`, the result or the suspension marker, as
        // micronaut's `KotlinInterceptedMethodImpl` calls one from Java.
        let suspend = f.modifiers.contains(Modifiers::SUSPEND);
        if suspend {
            projected.params = self.suspend_params(&projected.params, f, return_policy);
            projected.return_type = Some(named(&["java", "lang"], "Object", Box::new([])));
        }
        for params in overloads {
            let mut copy = projected.clone();
            copy.params = self.params(&params, method_policy);
            if suspend {
                copy.params = self.suspend_params(&copy.params, f, return_policy);
            }
            members.append(MemberItem::Method(copy), kotlin.clone());
        }
        self.type_params.truncate(saved_tp_len);
        MemberItem::Method(projected)
    }

    /// `params` with the continuation a `suspend` function `f` takes last:
    /// A continuation of `f`'s result, `Unit` where it writes none, and
    /// any continuation where an expression body leaves it to inference.
    fn suspend_params(
        &self,
        params: &[ParamItem],
        f: &FunctionItem,
        return_policy: WildcardPolicy,
    ) -> Box<[ParamItem]> {
        let scope = self.mapping_scope();
        let args = match &f.return_type {
            Some(t) => self.types.continuation_args(t, return_policy, &scope),
            None if f.has_expression_body => Box::new([TypeRef::Wildcard { bound: None }]),
            None => self.types.continuation_args(
                &named(&["kotlin"], "Unit", Box::new([])),
                return_policy,
                &scope,
            ),
        };
        let continuation = ParamItem {
            name: Name::new("$completion"),
            type_ref: named(&["kotlin", "coroutines"], "Continuation", args),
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
        let field_policy = self.wildcards.apply(&p.annotations).for_return_or_field();
        MemberItem::Field(FieldItem {
            ast_id: p.ast_id,
            name: Name::new(name),
            visibility: jvm_visibility(p.visibility),
            modifiers,
            type_ref: p.type_ref.as_ref().map_or(TypeRef::Error, |t| {
                self.map_type(t, Position::Top, field_policy)
            }),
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
        let policy = self.wildcards.apply(&p.annotations);
        let mut params = p.context_params.to_vec();
        for param in &mut params {
            let param_policy = policy.apply(&param.annotations);
            param.type_ref = self.map_type(&param.type_ref, Position::Top, param_policy);
        }
        if let Some(receiver) = &p.receiver_type {
            params.push(ParamItem {
                name: Name::new(format!("$this${}", p.name)),
                type_ref: self.map_type(receiver, Position::Top, policy),
                has_default: false,
                annotations: Box::default(),
                modifiers: Modifiers::EMPTY,
            });
        }
        params
    }

    fn getter(&mut self, p: &PropertyItem, name: SmolStr, is_static: bool) -> FunctionItem {
        let saved_tp_len = self.type_params.len();
        self.type_params
            .extend(p.type_params.iter().map(|tp| tp.name.clone()));
        let return_policy = self.wildcards.apply(&p.annotations).for_return_or_field();
        let item = FunctionItem {
            ast_id: p.ast_id,
            name: Name::new(name),
            visibility: jvm_visibility(p.visibility),
            modifiers: accessor_modifiers(p, is_static),
            type_params: self.type_params(&p.type_params),
            params: self.accessor_params(p).into_boxed_slice(),
            // A property whose type Kotlin infers has a getter shaped as an
            // expression-bodied function: no written result, which readers
            // infer from the property's body and never take as `void`.
            return_type: p
                .type_ref
                .as_ref()
                .map(|t| self.map_type(t, Position::Top, return_policy)),
            receiver_type: None,
            context_params: Box::new([]),
            annotations: p.annotations.clone(),
            has_body: false,
            has_expression_body: p.type_ref.is_none(),
            has_default_value: false,
            throws: Box::new([]),
        };
        self.type_params.truncate(saved_tp_len);
        item
    }

    fn setter(&mut self, p: &PropertyItem, name: SmolStr, is_static: bool) -> FunctionItem {
        let saved_tp_len = self.type_params.len();
        self.type_params
            .extend(p.type_params.iter().map(|tp| tp.name.clone()));
        let param_policy = self.wildcards.apply(&p.annotations);
        let param = ParamItem {
            name: Name::new("value"),
            type_ref: p.type_ref.as_ref().map_or(TypeRef::Error, |t| {
                self.map_type(t, Position::Top, param_policy)
            }),
            has_default: false,
            annotations: Box::new([]),
            modifiers: Modifiers::EMPTY,
        };
        let item = FunctionItem {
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
        };
        self.type_params.truncate(saved_tp_len);
        item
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

    /// The names in scope where the projector maps a type now.
    fn mapping_scope(&self) -> MappingScope<'_> {
        MappingScope {
            package: &self.package,
            class_scope: &self.class_scope,
            type_params: &self.type_params,
        }
    }

    fn map_type(&self, t: &TypeRef, position: Position, policy: WildcardPolicy) -> TypeRef {
        self.types.map(t, position, policy, &self.mapping_scope())
    }

    fn params(&mut self, params: &[ParamItem], policy: WildcardPolicy) -> Box<[ParamItem]> {
        params
            .iter()
            .map(|p| {
                let mut p = p.clone();
                let param_policy = policy.apply(&p.annotations);
                let mapped = self.map_type(&p.type_ref, Position::Top, param_policy);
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
                    .map(|b| self.map_type(b, Position::Reference, WildcardPolicy::Suppress))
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

/// The private parameterless constructor a sealed class that declares none
/// has on the JVM, which Java would otherwise read as the public default one.
fn implicit_sealed_constructor(
    class: &ClassItem,
    loc: &ItemLoc,
) -> Option<(ConstructorItem, KotlinDecl)> {
    let declares = class
        .members
        .iter()
        .any(|m| matches!(m, MemberItem::Constructor(_)));
    if class.kind != ClassKind::Class || !class.modifiers.contains(Modifiers::SEALED) || declares {
        return None;
    }
    let constructor = ConstructorItem {
        ast_id: class.ast_id,
        visibility: Visibility::Private,
        modifiers: Modifiers::EMPTY,
        type_params: Box::default(),
        params: Box::default(),
        annotations: Box::default(),
        throws: Box::default(),
    };
    let kotlin = KotlinDecl {
        loc: loc.clone(),
        member_index: None,
    };
    Some((constructor, kotlin))
}

/// `class` with each primary constructor parameter `defaults` marks given a
/// default.
fn with_primary_defaults(class: &ClassItem, defaults: &[bool]) -> ClassItem {
    let mut class = class.clone();
    for member in &mut class.members {
        if let MemberItem::Constructor(c) = member
            && c.modifiers.contains(Modifiers::PRIMARY)
            && c.params.len() == defaults.len()
        {
            for (param, &has_default) in c.params.iter_mut().zip(defaults) {
                param.has_default |= has_default;
            }
        }
    }
    class
}

/// The parameterless constructor kotlinc adds to `class`, the class at `loc`
/// projected as `members` so far, when every parameter of its primary
/// constructor has a default (`JvmDefaultConstructorLowering`): an ordinary
/// class that is not inner, sealed or a value class, whose primary
/// constructor is not private and which has no parameterless constructor
/// yet, declared or from `@JvmOverloads`.
fn default_constructor(
    class: &ClassItem,
    loc: &ItemLoc,
    members: &Members,
) -> Option<(ConstructorItem, KotlinDecl)> {
    let excluded = Modifiers::INNER | Modifiers::SEALED | Modifiers::VALUE | Modifiers::INLINE;
    if class.kind != ClassKind::Class || class.modifiers.0 & excluded.0 != 0 {
        return None;
    }
    let (index, primary) = class.members.iter().zip(0..).find_map(|(m, i)| match m {
        MemberItem::Constructor(c) if c.modifiers.contains(Modifiers::PRIMARY) => Some((i, c)),
        _ => None,
    })?;
    let parameterless = members
        .slots
        .iter()
        .chain(members.appended.iter().map(|(member, _)| member))
        .any(|m| matches!(m, MemberItem::Constructor(c) if c.params.is_empty()));
    if parameterless
        || primary.visibility == Visibility::Private
        || !primary.params.iter().all(ParamItem::has_default)
    {
        return None;
    }
    let constructor = ConstructorItem {
        visibility: jvm_visibility(primary.visibility),
        params: Box::default(),
        ..primary.clone()
    };
    let kotlin = KotlinDecl {
        loc: loc.clone(),
        member_index: Some(index),
    };
    Some((constructor, kotlin))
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

    fn is_final_type_arg(&self, ty: &TypeRef, scope: &MappingScope<'_>) -> bool {
        match ty.unannotated() {
            TypeRef::Primitive(_) | TypeRef::Array { .. } => true,
            TypeRef::TypeVariable { .. }
            | TypeRef::Wildcard { .. }
            | TypeRef::Intersection(_)
            | TypeRef::Function { .. }
            | TypeRef::Error => false,
            TypeRef::DefinitelyNonNull(inner) => self.is_final_type_arg(inner, scope),
            TypeRef::Named {
                qualifier,
                name,
                type_args,
                ..
            } => {
                if qualifier.is_empty() && type_args.is_empty() && scope.is_type_param(name) {
                    return false;
                }
                if let Some(kotlin) = self.builtin(qualifier, name) {
                    return kotlin_primitive(&kotlin).is_some()
                        || primitive_array(&kotlin).is_some()
                        || matches!(
                            kotlin.as_str(),
                            "kotlin.String" | "kotlin.Unit" | "kotlin.Nothing" | "kotlin.Array"
                        );
                }
                self.value_classes.is_final_class(scope, ty.unannotated())
            }
            TypeRef::Annotated { .. } => false,
        }
    }

    /// The JVM continuation's type arguments for a written suspend result.
    fn continuation_args(
        &self,
        result: &TypeRef,
        policy: WildcardPolicy,
        scope: &MappingScope<'_>,
    ) -> Box<[TypeRef]> {
        if let TypeRef::Named {
            qualifier,
            name,
            nullable,
            ..
        } = result.unannotated()
            && self.builtin(qualifier, name).as_deref() == Some("kotlin.Nothing")
        {
            // Kotlinc's contravariant bottom type is an unbounded wildcard;
            // the nullable bottom type erases the continuation signature.
            return if *nullable == Nullability::Nullable {
                Box::new([])
            } else {
                Box::new([TypeRef::Wildcard { bound: None }])
            };
        }
        Box::new([TypeRef::Wildcard {
            bound: Some((
                WildcardBound::Super,
                Box::new(self.map(result, Position::Reference, policy, scope)),
            )),
        }])
    }

    fn argument(
        &self,
        arg: &TypeRef,
        variance: Option<WildcardBound>,
        policy: WildcardPolicy,
        scope: &MappingScope<'_>,
    ) -> TypeRef {
        let (annotations, inner) = match arg {
            TypeRef::Annotated {
                annotations, inner, ..
            } => (annotations.as_ref(), inner.as_ref()),
            other => (&[][..], other),
        };
        let suppress = jvm_suppress_wildcards(annotations);
        let explicit_wildcard = has_annotation(annotations, "JvmWildcard");
        let arg_policy = policy.apply(annotations);
        // Inside an invariant type parameter (such as `MutableList<E>` or
        // `Array<T>`), kotlinc suppresses nested declaration-site wildcards
        // unless re-enabled by `@JvmSuppressWildcards(false)`.
        let inner_policy = if variance.is_some() {
            arg_policy
        } else {
            WildcardPolicy::for_invariant_arg(annotations)
        };
        let mapped = self.map(inner, Position::Reference, inner_policy, scope);
        if matches!(mapped, TypeRef::Wildcard { .. }) || suppress == Some(true) {
            return mapped;
        }
        let Some(bound) = variance else {
            return mapped;
        };
        let emit_wildcard = if explicit_wildcard {
            true
        } else if arg_policy.emits_use_site() {
            match bound {
                WildcardBound::Super => true,
                WildcardBound::Extends => !self.is_final_type_arg(inner, scope),
            }
        } else {
            false
        };
        if !emit_wildcard {
            return mapped;
        }
        TypeRef::Wildcard {
            bound: Some((bound, Box::new(mapped))),
        }
    }

    fn map(
        &self,
        t: &TypeRef,
        position: Position,
        policy: WildcardPolicy,
        scope: &MappingScope<'_>,
    ) -> TypeRef {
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
                let Some(kotlin) = self.builtin(qualifier, name) else {
                    let mapped_args = type_args
                        .iter()
                        .enumerate()
                        .map(|(i, a)| {
                            let variance = self.value_classes.type_param_variance(scope, t, i);
                            self.argument(a, variance, policy, scope)
                        })
                        .collect();
                    return TypeRef::Named {
                        qualifier: qualifier.clone(),
                        name: name.clone(),
                        type_args: mapped_args,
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
                            element: Box::new(self.map(
                                &unvaried(element),
                                Position::Reference,
                                WildcardPolicy::Suppress,
                                scope,
                            )),
                        },
                        None => TypeRef::Error,
                    },
                    _ => {
                        let mapped =
                            crate::jvm_mapped_name(&kotlin, vlie_common::TargetPlatform::Jvm);
                        let (pkg, class) = split_jvm_name(mapped);
                        let mapped_args = type_args
                            .iter()
                            .enumerate()
                            .map(|(i, a)| {
                                let variance = builtin_variance(&kotlin, i);
                                self.argument(a, variance, policy, scope)
                            })
                            .collect();
                        java_named(&pkg, &class, mapped_args, *nullable)
                    }
                }
            }
            TypeRef::Annotated {
                annotations, inner, ..
            } => {
                let inner_policy = policy.apply(annotations);
                self.map(inner, position, inner_policy, scope)
            }
            TypeRef::DefinitelyNonNull(inner) => self.map(inner, position, policy, scope),
            TypeRef::Function {
                context,
                receiver,
                params,
                ret,
                nullable,
                ..
            } => {
                let mut args: Vec<TypeRef> = context
                    .iter()
                    .chain(receiver.as_deref())
                    .chain(params.iter())
                    .map(|part| self.argument(part, Some(WildcardBound::Super), policy, scope))
                    .collect();
                args.push(self.argument(ret.as_ref(), Some(WildcardBound::Extends), policy, scope));
                let class = format!("Function{}", args.len() - 1);
                java_named(
                    &["kotlin", "jvm", "functions"],
                    &class,
                    args.into_boxed_slice(),
                    *nullable,
                )
            }
            TypeRef::Array { element, nullable } => TypeRef::Array {
                nullable: *nullable,
                element: Box::new(self.map(
                    element,
                    Position::Reference,
                    WildcardPolicy::Suppress,
                    scope,
                )),
            },
            TypeRef::Wildcard { bound } => TypeRef::Wildcard {
                bound: bound.as_ref().map(|(kind, b)| {
                    (
                        *kind,
                        Box::new(self.map(b, Position::Reference, policy, scope)),
                    )
                }),
            },
            TypeRef::Intersection(parts) => TypeRef::Intersection(
                parts
                    .iter()
                    .map(|p| self.map(p, Position::Reference, policy, scope))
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
            &|_| None,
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
    fn declaration_site_variance_wildcards_follow_kotlinc_rules() {
        let view = projection(
            "class Sample {\n\
                 fun params(\n\
                     a: Set<Annotation>,\n\
                     b: Set<String>,\n\
                     c: List<Number>,\n\
                     d: List<Any>,\n\
                     e: Comparable<String>,\n\
                     f: MutableList<List<Number>>,\n\
                     g: Map<Number, Number>,\n\
                     h: Map.Entry<Number, Number>,\n\
                 ): Set<Annotation> = a\n\
                 var prop: List<Number> = emptyList()\n\
                 @JvmSuppressWildcards\n\
                 fun suppressed(a: Set<Annotation>, @JvmSuppressWildcards(false) b: Set<Annotation>): Set<Annotation> = a\n\
             }\n\
             @JvmSuppressWildcards(false)\n\
             class UnsuppressedReturns {\n\
                 fun retList(): List<Number> = emptyList()\n\
                 fun retNested(): List<List<Number>> = emptyList()\n\
                 val propVal: List<Number> = emptyList()\n\
                 @JvmField val fieldVal: List<Number> = emptyList()\n\
                 @JvmSuppressWildcards(true)\n\
                 fun overrideTrue(x: List<Number>): List<Number> = x\n\
             }\n",
            None,
        );
        let sample = class(&view.tree, "Sample");
        fn method<'a>(cls: &'a ClassItem, name: &str) -> &'a FunctionItem {
            cls.members
                .iter()
                .find_map(|m| match m {
                    MemberItem::Method(f) if f.name.as_str() == name => Some(f),
                    _ => None,
                })
                .unwrap_or_else(|| panic!("missing method {name}"))
        }
        fn field<'a>(cls: &'a ClassItem, name: &str) -> &'a FieldItem {
            cls.members
                .iter()
                .find_map(|m| match m {
                    MemberItem::Field(f) if f.name.as_str() == name => Some(f),
                    _ => None,
                })
                .unwrap_or_else(|| panic!("missing field {name}"))
        }
        fn arg(ty: &TypeRef, index: usize) -> &TypeRef {
            match ty {
                TypeRef::Named { type_args, .. } => &type_args[index],
                other => panic!("expected named type, got {other:?}"),
            }
        }

        let params = method(sample, "params");
        assert!(matches!(
            arg(&params.params[0].type_ref, 0),
            TypeRef::Wildcard {
                bound: Some((WildcardBound::Extends, _))
            }
        ));
        assert!(matches!(
            arg(&params.params[1].type_ref, 0),
            TypeRef::Named { .. }
        ));
        assert!(matches!(
            arg(&params.params[2].type_ref, 0),
            TypeRef::Wildcard {
                bound: Some((WildcardBound::Extends, _))
            }
        ));
        assert!(matches!(
            arg(&params.params[3].type_ref, 0),
            TypeRef::Wildcard {
                bound: Some((WildcardBound::Extends, _))
            }
        ));
        assert!(matches!(
            arg(&params.params[4].type_ref, 0),
            TypeRef::Wildcard {
                bound: Some((WildcardBound::Super, _))
            }
        ));
        assert!(matches!(
            arg(arg(&params.params[5].type_ref, 0), 0),
            TypeRef::Named { .. }
        ));
        // Map<Number, Number> -> Map<Number, ? extends Number>
        assert!(matches!(
            arg(&params.params[6].type_ref, 0),
            TypeRef::Named { .. }
        ));
        assert!(matches!(
            arg(&params.params[6].type_ref, 1),
            TypeRef::Wildcard {
                bound: Some((WildcardBound::Extends, _))
            }
        ));
        // Map.Entry<Number, Number> -> Map.Entry<? extends Number, ? extends Number>
        assert!(matches!(
            arg(&params.params[7].type_ref, 0),
            TypeRef::Wildcard {
                bound: Some((WildcardBound::Extends, _))
            }
        ));
        assert!(matches!(
            arg(&params.params[7].type_ref, 1),
            TypeRef::Wildcard {
                bound: Some((WildcardBound::Extends, _))
            }
        ));
        assert!(matches!(
            arg(params.return_type.as_ref().unwrap(), 0),
            TypeRef::Named { .. }
        ));

        assert!(matches!(
            arg(method(sample, "getProp").return_type.as_ref().unwrap(), 0),
            TypeRef::Named { .. }
        ));
        assert!(matches!(
            arg(&method(sample, "setProp").params[0].type_ref, 0),
            TypeRef::Wildcard {
                bound: Some((WildcardBound::Extends, _))
            }
        ));

        let suppressed = method(sample, "suppressed");
        assert!(matches!(
            arg(&suppressed.params[0].type_ref, 0),
            TypeRef::Named { .. }
        ));
        assert!(matches!(
            arg(&suppressed.params[1].type_ref, 0),
            TypeRef::Wildcard {
                bound: Some((WildcardBound::Extends, _))
            }
        ));

        // Class-level @JvmSuppressWildcards(false) inherits into return, nested return, getter, and field.
        let unsuppressed = class(&view.tree, "UnsuppressedReturns");
        assert!(matches!(
            arg(
                method(unsuppressed, "retList")
                    .return_type
                    .as_ref()
                    .unwrap(),
                0
            ),
            TypeRef::Wildcard {
                bound: Some((WildcardBound::Extends, _))
            }
        ));
        let TypeRef::Wildcard {
            bound: Some((WildcardBound::Extends, inner_list)),
        } = arg(
            method(unsuppressed, "retNested")
                .return_type
                .as_ref()
                .unwrap(),
            0,
        )
        else {
            panic!("expected outer return wildcard");
        };
        assert!(matches!(
            arg(inner_list, 0),
            TypeRef::Wildcard {
                bound: Some((WildcardBound::Extends, _))
            }
        ));
        assert!(matches!(
            arg(
                method(unsuppressed, "getPropVal")
                    .return_type
                    .as_ref()
                    .unwrap(),
                0
            ),
            TypeRef::Wildcard {
                bound: Some((WildcardBound::Extends, _))
            }
        ));
        assert!(matches!(
            arg(&field(unsuppressed, "fieldVal").type_ref, 0),
            TypeRef::Wildcard {
                bound: Some((WildcardBound::Extends, _))
            }
        ));
        let override_true = method(unsuppressed, "overrideTrue");
        assert!(matches!(
            arg(&override_true.params[0].type_ref, 0),
            TypeRef::Named { .. }
        ));
        assert!(matches!(
            arg(override_true.return_type.as_ref().unwrap(), 0),
            TypeRef::Named { .. }
        ));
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
