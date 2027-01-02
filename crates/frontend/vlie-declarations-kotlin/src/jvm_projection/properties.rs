// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Kotlin property, backing field, and accessor projection to JVM members.

use crate::override_visibility::Overriding;
use smol_str::{SmolStr, format_smolstr};
use vlie_declaration_types::ItemLoc;
use vlie_item_tree::jvm_names::{self, Container, JvmNameKind};
use vlie_item_tree::{
    Annotation, ClassItem, FieldItem, FunctionItem, MemberItem, Modifiers, Name, ParamItem,
    PrimitiveType, PropertyItem, TypeRef, Visibility,
};

use super::members::{
    Signature, Site, VALUE_METHOD, hidden, is_hidden_deprecation, jvm_visibility, take_value,
    unnamed,
};
use super::types::Position;
use super::wildcards::WildcardPolicy;
use super::{KotlinDecl, Members, Projector};

impl Projector<'_> {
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
        site: Site<'_>,
        kotlin: &KotlinDecl,
        members: &mut Members,
    ) -> MemberItem {
        let Site {
            container,
            fields_on_outer,
            ..
        } = site;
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
        let mut names = self.property_names(p, container);
        // The entries of an enum are no property its source declares.
        let implied = p.modifiers.contains(Modifiers::SYNTHETIC);
        let backed = !implied && has_backing_field(p, &names);
        names.retain(|jvm| match jvm.kind {
            JvmNameKind::Field => !field_is_synthetic(p),
            // kotlinc gives a value class no getter for a value that isn't
            // public.
            JvmNameKind::Getter => {
                !accessor_is_synthetic(p, false)
                    && (p.visibility == Visibility::Public || !is_wrapped_property(site, p))
            }
            JvmNameKind::Setter => !accessor_is_synthetic(p, true),
            _ => true,
        });
        // The value itself is read from the boxed class Java can hold.
        let value = self.receiver_value(site).filter(|_| {
            !p.modifiers.contains(Modifiers::OVERRIDE) && !is_wrapped_property(site, p)
        });
        let mut slot = None;
        for jvm in &mut names {
            let member = match jvm.kind {
                JvmNameKind::Field => {
                    // `@JvmField` puts a companion's field on the class around
                    // it, an interface included.
                    if container == Container::Companion
                        && (fields_on_outer || jvm_names::property_field_has(p, "JvmField"))
                    {
                        continue;
                    }
                    self.field(p, jvm.name.clone(), jvm.is_static)
                }
                JvmNameKind::Getter | JvmNameKind::Setter => {
                    let setter = jvm.kind == JvmNameKind::Setter;
                    let is_static = jvm.is_static && container != Container::Companion;
                    let mut accessor = if setter {
                        self.setter(p, jvm.name.clone(), is_static)
                    } else {
                        self.getter(p, jvm.name.clone(), is_static, &kotlin.loc)
                    };
                    if let Some(value) = &value {
                        if jvm.suffix.is_empty() && !jvm.pinned {
                            jvm_names::mangle(jvm, Some(VALUE_METHOD), None);
                            accessor.name = Name::new(jvm.name.as_str());
                        }
                        take_value(&mut accessor, value);
                    }
                    if implied {
                        accessor.modifiers = Modifiers::STATIC;
                    }
                    // An interface's accessor is abstract unless the property
                    // writes its body, and never final.
                    if site.in_interface() {
                        let written = p.accessors.iter().any(|a| a.setter == setter && a.has_body);
                        accessor.modifiers = if written && self.default_methods {
                            Modifiers::DEFAULT
                        } else {
                            Modifiers::ABSTRACT
                        };
                    }
                    MemberItem::Method(accessor)
                }
                _ => continue,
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
        if backed && !site.in_interface() && !fields_on_outer {
            let field = self.backing_field(
                p,
                matches!(
                    container,
                    Container::TopLevel | Container::Object | Container::Companion
                ),
            );
            if slot.is_none() {
                slot = Some(field);
            } else {
                members.append(field, kotlin.clone());
            }
        }
        slot.unwrap_or_else(|| hidden(p.ast_id))
    }

    /// The private field holding the value of `p`.
    pub(super) fn backing_field(&mut self, p: &PropertyItem, is_static: bool) -> MemberItem {
        let mut field = self.field(p, p.name.as_str().into(), is_static);
        if let MemberItem::Field(field) = &mut field {
            field.visibility = Visibility::Private;
        }
        field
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
        // kotlinc maps the type of a field that can be written as a setter's.
        let default = if p.is_var {
            WildcardPolicy::Parameter
        } else {
            WildcardPolicy::Return
        };
        let field_policy = WildcardPolicy::written(&p.annotations)
            .or(self.wildcards)
            .unwrap_or(default);
        // Java assigns a `lateinit` field as it calls the setter.
        let visibility = if p.modifiers.contains(Modifiers::LATEINIT) {
            p.setter_visibility.unwrap_or(p.visibility)
        } else {
            p.visibility
        };
        MemberItem::Field(FieldItem {
            ast_id: p.ast_id,
            name: Name::new(name),
            visibility: jvm_visibility(visibility),
            modifiers,
            type_ref: p.type_ref.as_ref().map_or(TypeRef::Error, |t| {
                self.map_type(t, Position::Top, field_policy)
            }),
            annotations: p.annotations.clone(),
            has_initializer: p.has_initializer,
        })
    }

    pub(super) fn property_names(
        &mut self,
        p: &PropertyItem,
        container: Container,
    ) -> Vec<jvm_names::JvmName> {
        let saved_tp_len = self.type_params.len();
        self.type_params.extend(p.type_params.iter().cloned());
        let mut names = jvm_names::property(p, container);
        for jvm in &mut names {
            let (visibility, setter) = match jvm.kind {
                JvmNameKind::Getter => (p.visibility, false),
                JvmNameKind::Setter => (p.setter_visibility.unwrap_or(p.visibility), true),
                _ => continue,
            };
            let value = p.type_ref.as_ref().filter(|_| setter);
            let params: Vec<ParamItem> = p
                .context_params
                .iter()
                .cloned()
                .chain(p.receiver_type.iter().chain(value).map(unnamed))
                .collect();
            self.mangle(
                jvm,
                Signature {
                    params: params.iter(),
                    result: p
                        .type_ref
                        .as_ref()
                        .filter(|_| !setter && container != Container::TopLevel),
                    suspend: false,
                    of_value: false,
                },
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
        let policy = self.wildcards.unwrap_or(WildcardPolicy::Parameter);
        let mut params = self.params(&p.context_params, policy).into_vec();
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
        loc: &ItemLoc,
    ) -> FunctionItem {
        let saved_tp_len = self.type_params.len();
        self.type_params.extend(p.type_params.iter().cloned());
        let return_policy = self.wildcards.unwrap_or(WildcardPolicy::Return);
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
            return_type: p.type_ref.as_ref().map(|t| {
                self.result(t, Position::Top, return_policy, || {
                    p.modifiers.contains(Modifiers::OVERRIDE)
                        && (self.boxed)(loc, &Overriding::of_property(p))
                })
            }),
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
        self.type_params.extend(p.type_params.iter().cloned());
        let param_policy = self.wildcards.unwrap_or(WildcardPolicy::Parameter);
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
        loc: &ItemLoc,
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
        let mut p = p.clone();
        p.type_ref = p
            .type_ref
            .map(|t| self.types.annotation_element(&t, &self.mapping_scope()));
        let mut element = self.getter(&p, SmolStr::new(p.name.as_str()), false, loc);
        element.modifiers = Modifiers::ABSTRACT;
        element.has_default_value = has_default;
        element
    }

    fn accessor_throws(&self, p: &PropertyItem, setter: bool) -> Box<[TypeRef]> {
        self.throws_from_iter(
            accessor_annotations(p, setter).filter(|a| a.simple_name_is("Throws")),
        )
    }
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

/// Whether the getter of `p`, or its setter, is synthetic. An annotation of
/// the property itself reaches them only as `@Deprecated`, and a `reified`
/// type parameter has no method to be called through.
pub(super) fn accessor_is_synthetic(p: &PropertyItem, setter: bool) -> bool {
    p.type_params.iter().any(|tp| tp.is_reified)
        || p.annotations
            .iter()
            .any(|a| a.use_site.is_none() && is_hidden_deprecation(a))
        || accessor_annotations(p, setter)
            .any(|a| a.simple_name_is("JvmSynthetic") || is_hidden_deprecation(a))
}

pub(super) fn field_is_synthetic(p: &PropertyItem) -> bool {
    jvm_names::property_field_has(p, "JvmSynthetic")
}

/// The annotations of the getter of `p`, or of its setter, written on the
/// accessor or with its use-site target.
fn accessor_annotations(p: &PropertyItem, setter: bool) -> impl Iterator<Item = &Annotation> {
    let target = if setter { "set" } else { "get" };
    let targeted = p.annotations.iter().filter(move |a| a.targets(target));
    let written = p
        .accessors
        .iter()
        .filter(move |a| a.setter == setter)
        .flat_map(|a| a.annotations.iter());
    targeted.chain(written)
}

/// Whether the value of `p`, whose JVM names are `names`, is in a private
/// field, which javac reports as inaccessible when Java names the property.
pub(super) fn has_backing_field(p: &PropertyItem, names: &[jvm_names::JvmName]) -> bool {
    !field_is_synthetic(p)
        && !names.iter().any(|jvm| jvm.kind == JvmNameKind::Field)
        && p.receiver_type.is_none()
        && !p.has_delegate
        && !p.modifiers.contains(Modifiers::ABSTRACT)
        && (p.has_initializer || !p.has_getter)
}

/// Whether `p` is the property of the value class at `site` that holds its
/// value: the one its primary constructor declares.
fn is_wrapped_property(site: Site<'_>, p: &PropertyItem) -> bool {
    site.class
        .filter(|class| class.modifiers.is_value_class())
        .and_then(|class| class.members.first())
        .is_some_and(|first| {
            matches!(first, MemberItem::Constructor(c)
                if c.params.iter().any(|param| param.name == p.name))
        })
}
