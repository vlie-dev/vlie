// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Member-level JVM projection: methods, properties, fields, constructors,
//! accessors, mangling, and `@JvmOverloads` / `@Throws` / `@JvmSynthetic`.

use smol_str::{SmolStr, format_smolstr};

use crate::override_visibility::Overriding;
use vlie_declaration_types::ItemLoc;
use vlie_item_tree::item_tree::{
    Annotation, ClassItem, ClassKind, ConstructorItem, FieldItem, FileAstId, FunctionItem,
    InitializerItem, MemberItem, Modifiers, Name, Nullability, ParamItem, PrimitiveType,
    PropertyItem, TypeParam, TypeRef, Visibility,
};
use vlie_item_tree::jvm_names::{self, Container, JvmNameKind};

use super::types::{Position, is_object, named};
use super::wildcards::{MappingScope, WildcardPolicy};
use super::{KotlinDecl, Members, Projector};

impl Projector<'_> {
    /// The method a Kotlin function is in `container`, with an
    /// `@JvmOverloads` copy appended for each defaulted parameter dropped.
    pub(super) fn method(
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
        let base_jvm = jvm_names::function(f, container).into_iter().next();
        let mut projected = f.clone();
        if let Some(jvm) = &base_jvm {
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
        if in_interface {
            if !f.has_body {
                projected.modifiers |= Modifiers::ABSTRACT;
            }
        } else if !f.modifiers.contains(Modifiers::OPEN)
            && !f.modifiers.contains(Modifiers::ABSTRACT)
            && (!f.modifiers.contains(Modifiers::OVERRIDE)
                || f.modifiers.contains(Modifiers::FINAL))
        {
            projected.modifiers |= Modifiers::FINAL;
        }
        let saved_tp_len = self.type_params.len();
        self.type_params
            .extend(f.type_params.iter().map(|tp| tp.name.clone()));
        projected.type_params = self.type_params(&f.type_params);
        projected.throws = self.throws_of(&f.annotations);

        let owned_written: Vec<ParamItem>;
        let written: &[ParamItem] = if f.context_params.is_empty() && f.receiver_type.is_none() {
            &f.params
        } else {
            let receiver = f.receiver_type.as_ref().map(|r| ParamItem {
                name: Name::new(format_smolstr!("$this${}", f.name)),
                type_ref: r.clone(),
                has_default: false,
                annotations: Box::new([]),
                modifiers: Modifiers::EMPTY,
            });
            owned_written = f
                .context_params
                .iter()
                .cloned()
                .chain(receiver)
                .chain(f.params.iter().cloned())
                .collect();
            &owned_written
        };

        let module_suffix = jvm_names::internal_module_suffix(
            self.module.as_deref(),
            container,
            visibility,
            has_annotation(&f.annotations, "PublishedApi"),
        )
        .map(smol_str::SmolStr::new);
        let return_for_mangle = f
            .return_type
            .as_ref()
            .filter(|_| container != Container::TopLevel);

        let mut recorded_names = Vec::new();
        if let Some(mut jvm) = base_jvm.clone() {
            self.mangle(
                &mut jvm,
                written.iter().map(|p| &p.type_ref),
                return_for_mangle,
                module_suffix.as_deref(),
            );
            projected.name = Name::new(jvm.name.as_str());
            recorded_names.push(jvm);
        }

        let method_policy = self.wildcards.apply(&f.annotations);
        let return_policy = method_policy.for_return_or_field();
        let overloads = overload_params(written, &f.annotations);
        projected.params = self.params(written, method_policy);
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
            if let Some(mut jvm) = base_jvm.clone() {
                self.mangle(
                    &mut jvm,
                    params.iter().map(|p| &p.type_ref),
                    return_for_mangle,
                    module_suffix.as_deref(),
                );
                copy.name = Name::new(jvm.name.as_str());
                if !recorded_names.iter().any(|seen| seen.name == jvm.name) {
                    recorded_names.push(jvm);
                }
            }
            copy.params = self.params(&params, method_policy);
            if suspend {
                copy.params = self.suspend_params(&copy.params, f, return_policy);
            }
            members.append(MemberItem::Method(copy), kotlin.clone());
        }
        if !recorded_names.is_empty() {
            let entry = self.names.entry(f.ast_id).or_default();
            for jvm in recorded_names {
                if !entry
                    .iter()
                    .any(|seen| seen.kind == jvm.kind && seen.name == jvm.name)
                {
                    entry.push(jvm);
                }
            }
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

    /// Resolve an overriding property's inherited member and setter
    /// visibilities (ADR-0696). Returns `None` when `p` is not an override.
    pub(super) fn resolve_property_visibility(
        &self,
        p: &PropertyItem,
        loc: &ItemLoc,
    ) -> Option<PropertyItem> {
        if !p.modifiers.contains(Modifiers::OVERRIDE) {
            return None;
        }
        let pair = (self.inherited)(loc, &Overriding::of_property(p));
        Some(PropertyItem {
            visibility: if p.modifiers.contains(Modifiers::INHERITED_VISIBILITY) {
                pair.member
            } else {
                p.visibility
            },
            setter_visibility: p.setter_visibility.or(pair.setter),
            ..p.clone()
        })
    }

    /// The slot member a Kotlin property is in `container`: its getter, or
    /// its field when Java reads the field, with its setter and its
    /// backing field appended. A companion's static field lives on the
    /// outer class, so its slot hides.
    pub(super) fn property(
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
        let p = match self.resolve_property_visibility(p, &kotlin.loc) {
            Some(resolved) => {
                inherited = resolved;
                &inherited
            }
            None => p,
        };
        let field_synthetic = jvm_names::property_field_has(p, "JvmSynthetic");
        let mut names = self.property_names(p, container);
        names.retain(|jvm| match jvm.kind {
            JvmNameKind::Field => !field_synthetic,
            JvmNameKind::Getter => !jvm_names::property_accessor_has(p, false, "JvmSynthetic"),
            JvmNameKind::Setter => !jvm_names::property_accessor_has(p, true, "JvmSynthetic"),
            _ => true,
        });
        let mut slot = None;
        let mut field_named = false;
        for jvm in &names {
            let member = match jvm.kind {
                JvmNameKind::Field => {
                    field_named = true;
                    if container == Container::Companion && jvm.is_static {
                        continue;
                    }
                    self.field(p, jvm.name.clone(), jvm.is_static)
                }
                JvmNameKind::Getter => MemberItem::Method(self.getter(
                    p,
                    jvm.name.clone(),
                    jvm.is_static && container != Container::Companion,
                )),
                JvmNameKind::Setter => MemberItem::Method(self.setter(
                    p,
                    jvm.name.clone(),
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
        if !names.is_empty() {
            let entry = self.names.entry(p.ast_id).or_default();
            for jvm in names {
                if !entry
                    .iter()
                    .any(|seen| seen.kind == jvm.kind && seen.name == jvm.name)
                {
                    entry.push(jvm);
                }
            }
        }
        // The private field holding the value, which javac reports as
        // inaccessible when Java names the property.
        let backing = !field_synthetic
            && !field_named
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

    pub(super) fn field(&mut self, p: &PropertyItem, name: SmolStr, is_static: bool) -> MemberItem {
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
        let scope = self.mapping_scope();
        let hash = self.types.value_classes.suffix(&scope, params, result);
        jvm_names::mangle(jvm, hash.as_deref(), module);
    }

    pub(super) fn property_names(
        &mut self,
        p: &PropertyItem,
        container: Container,
    ) -> Vec<jvm_names::JvmName> {
        let saved_tp_len = self.type_params.len();
        self.type_params
            .extend(p.type_params.iter().map(|tp| tp.name.clone()));
        let mut names = jvm_names::property(p, container);
        for jvm in &mut names {
            let (visibility, setter) = match jvm.kind {
                JvmNameKind::Getter => (p.visibility, false),
                JvmNameKind::Setter => (p.setter_visibility.unwrap_or(p.visibility), true),
                _ => continue,
            };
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
                    jvm_names::property_accessor_has(p, setter, "PublishedApi"),
                ),
            );
        }
        self.type_params.truncate(saved_tp_len);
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
                name: Name::new(format_smolstr!("$this${}", p.name)),
                type_ref: self.map_type(receiver, Position::Top, policy),
                has_default: false,
                annotations: Box::default(),
                modifiers: Modifiers::EMPTY,
            });
        }
        params
    }

    pub(super) fn getter(
        &mut self,
        p: &PropertyItem,
        name: SmolStr,
        is_static: bool,
    ) -> FunctionItem {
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
            throws: self.accessor_throws(p, false),
        };
        self.type_params.truncate(saved_tp_len);
        item
    }

    pub(super) fn setter(
        &mut self,
        p: &PropertyItem,
        name: SmolStr,
        is_static: bool,
    ) -> FunctionItem {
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
            throws: self.accessor_throws(p, true),
        };
        self.type_params.truncate(saved_tp_len);
        item
    }

    /// The element an annotation class's property `p` is: an abstract
    /// method of its name, with a default where the constructor parameter
    /// declaring it has one, or where a property the class body declares
    /// writes an initializer or a delegate.
    pub(super) fn annotation_element(
        &mut self,
        p: &PropertyItem,
        class: &ClassItem,
    ) -> FunctionItem {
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
            class_scope: &self.class_scope,
            type_params: &self.type_params,
        }
    }

    pub(super) fn map_type(
        &self,
        t: &TypeRef,
        position: Position,
        policy: WildcardPolicy,
    ) -> TypeRef {
        self.types.map(t, position, policy, &self.mapping_scope())
    }

    pub(super) fn params(
        &mut self,
        params: &[ParamItem],
        policy: WildcardPolicy,
    ) -> Box<[ParamItem]> {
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
                        nullable: vlie_type_model::Nullability::Unknown,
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

    pub(super) fn type_params(&mut self, params: &[TypeParam]) -> Box<[TypeParam]> {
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
    pub(super) fn class_type(&self, path: &[Name]) -> TypeRef {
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

    pub(super) fn throws_of(&self, annotations: &[Annotation]) -> Box<[TypeRef]> {
        self.throws_from_iter(annotations.iter().filter(|a| a.simple_name_is("Throws")))
    }

    fn accessor_throws(&self, p: &PropertyItem, setter: bool) -> Box<[TypeRef]> {
        let target = if setter { "set" } else { "get" };
        let property_anns = p
            .annotations
            .iter()
            .filter(|a| a.simple_name_is("Throws") && a.targets(target));
        let accessor_anns = p
            .accessors
            .iter()
            .find(|a| a.setter == setter)
            .into_iter()
            .flat_map(|a| a.annotations.iter())
            .filter(|a| a.simple_name_is("Throws"));
        self.throws_from_iter(property_anns.chain(accessor_anns))
    }

    fn throws_from_iter<'a>(
        &self,
        annotations: impl Iterator<Item = &'a Annotation>,
    ) -> Box<[TypeRef]> {
        annotations
            .flat_map(|a| a.class_literal_args())
            .filter_map(|segments| {
                let (name, qualifier) = segments.split_last()?;
                let raw = TypeRef::Named {
                    name: name.clone(),
                    qualifier: qualifier.into(),
                    type_args: Box::default(),
                    qualifier_args: Box::default(),
                    nullable: Nullability::NotNull,
                };
                Some(self.map_type(&raw, Position::Reference, WildcardPolicy::Suppress))
            })
            .collect()
    }

    /// The parameterless constructor kotlinc adds to `class`, the class at
    /// `loc` projected as `members` so far, when every parameter of its
    /// primary constructor has a default (`JvmDefaultConstructorLowering`): an
    /// ordinary class that is not inner, sealed or a value class, whose
    /// primary constructor is neither private nor `@JvmSynthetic` and which
    /// has no parameterless constructor yet, declared or from `@JvmOverloads`.
    pub(super) fn default_constructor(
        &self,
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
            || has_annotation(&primary.annotations, "JvmSynthetic")
            || !primary.params.iter().all(ParamItem::has_default)
        {
            return None;
        }
        let constructor = ConstructorItem {
            visibility: jvm_visibility(primary.visibility),
            params: Box::default(),
            throws: self.throws_of(&primary.annotations),
            ..primary.clone()
        };
        let kotlin = KotlinDecl {
            loc: loc.clone(),
            member_index: Some(index),
        };
        Some((constructor, kotlin))
    }
}

/// A slot member no name finds, for a Kotlin member with no JVM member of
/// its own at that place.
pub(super) fn hidden(ast_id: FileAstId) -> MemberItem {
    MemberItem::Initializer(InitializerItem {
        ast_id,
        is_static: false,
    })
}

pub(super) fn has_annotation(annotations: &[Annotation], name: &str) -> bool {
    annotations.iter().any(|a| a.simple_name_is(name))
}

/// The parameter lists of the overloads `@JvmOverloads` adds, each with one
/// more trailing defaulted parameter dropped.
pub(super) fn overload_params(
    params: &[ParamItem],
    annotations: &[Annotation],
) -> Vec<Vec<ParamItem>> {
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

/// The private implicit constructor of a sealed class, enum, object or
/// companion object whose source declares none. Java otherwise sees the
/// public default constructor. An enum's synthetic name and ordinal are
/// excluded from the Java source parameter list.
pub(super) fn implicit_private_constructor(
    class: &ClassItem,
    loc: &ItemLoc,
) -> Option<(ConstructorItem, KotlinDecl)> {
    let declares = class
        .members
        .iter()
        .any(|m| matches!(m, MemberItem::Constructor(_)));
    let private = matches!(
        class.kind,
        ClassKind::Enum | ClassKind::Object | ClassKind::CompanionObject
    ) || (class.kind == ClassKind::Class
        && class.modifiers.contains(Modifiers::SEALED));
    if !private || declares {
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
pub(super) fn with_primary_defaults(class: &ClassItem, defaults: &[bool]) -> ClassItem {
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

fn accessor_modifiers(p: &PropertyItem, is_static: bool) -> Modifiers {
    let mut modifiers = Modifiers::FINAL;
    if p.modifiers.contains(Modifiers::OPEN)
        || (p.modifiers.contains(Modifiers::OVERRIDE) && !p.modifiers.contains(Modifiers::FINAL))
    {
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
pub(super) fn jvm_visibility(visibility: Visibility) -> Visibility {
    match visibility {
        Visibility::Internal => Visibility::Public,
        other => other,
    }
}
