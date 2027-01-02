// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Member-level JVM projection: methods, properties, fields, constructors,
//! accessors, mangling, and `@JvmOverloads` / `@Throws` / `@JvmSynthetic`.

use smol_str::format_smolstr;

use crate::override_visibility::Overriding;
use vlie_declaration_types::ItemLoc;
use vlie_item_tree::item_tree::{
    Annotation, ClassItem, ClassKind, ConstructorItem, FileAstId, FunctionItem, InitializerItem,
    MemberItem, Modifiers, Name, Nullability, ParamItem, PrimitiveType, TypeParam, TypeRef,
    Visibility,
};
use vlie_item_tree::jvm_names::{self, Container};

use super::types::{Position, array, is_object, named};
use super::wildcards::{MappingScope, WildcardPolicy};
use super::{KotlinDecl, Members, Projector};

/// What stands for the hash in the name of a value class's method that none
/// of its parameters mangles.
pub(super) const VALUE_METHOD: &str = "impl";

/// What kotlinc mangles a method's name by.
pub(super) struct Signature<'t, P> {
    pub(super) params: P,
    pub(super) result: Option<&'t TypeRef>,
    pub(super) suspend: bool,
    /// Whether the method is a static one of a value class.
    pub(super) of_value: bool,
}

/// Where a member sits.
#[derive(Copy, Clone)]
pub(super) struct Site<'a> {
    pub(super) container: Container,
    /// The member's class, `None` for a top-level member.
    pub(super) class: Option<&'a ClassItem>,
    /// Whether the static fields of this companion are on the class around it.
    pub(super) fields_on_outer: bool,
}

impl Site<'_> {
    pub(super) fn in_interface(&self) -> bool {
        self.class.is_some_and(|class| is_interface(class.kind))
    }
}

impl Projector<'_> {
    /// The method a Kotlin function is in `container`, with an
    /// `@JvmOverloads` copy appended for each defaulted parameter dropped.
    pub(super) fn method(
        &mut self,
        f: &FunctionItem,
        site: Site<'_>,
        kotlin: &KotlinDecl,
        members: &mut Members,
    ) -> MemberItem {
        let Site { container, .. } = site;
        let in_interface = site.in_interface();
        // A private function keeps its body out of an interface that can hold
        // none.
        let bodiless = in_interface && !self.default_methods;
        if is_synthetic(&f.annotations)
            || f.type_params.iter().any(|tp| tp.is_reified)
            || (bodiless && f.visibility == Visibility::Private)
        {
            return hidden(f.ast_id);
        }
        // An `actual` function has the defaults its `expect` one writes.
        let mut actualized = None;
        if f.modifiers.contains(Modifiers::ACTUAL)
            && has_annotation(&f.annotations, "JvmOverloads")
            && let Some(defaults) = (self.expected)(f.ast_id)
        {
            give_defaults(&mut actualized.insert(f.clone()).params, &defaults);
        }
        let f = actualized.as_ref().unwrap_or(f);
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
            if !f.has_body || bodiless {
                projected.modifiers |= Modifiers::ABSTRACT;
                projected.has_body = false;
            } else if projected.visibility != Visibility::Private {
                projected.modifiers |= Modifiers::DEFAULT;
            }
        } else if f.modifiers.contains(Modifiers::STATIC) {
            // What the compiler gives an enum, `values()`, is static alone.
        } else if !f.modifiers.contains(Modifiers::OPEN)
            && !f.modifiers.contains(Modifiers::ABSTRACT)
            && (!f.modifiers.contains(Modifiers::OVERRIDE)
                || f.modifiers.contains(Modifiers::FINAL))
        {
            projected.modifiers |= Modifiers::FINAL;
        }
        let saved_tp_len = self.type_params.len();
        self.type_params.extend(f.type_params.iter().cloned());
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

        let suspend = f.modifiers.contains(Modifiers::SUSPEND);
        // A value class has no object to call a method on, so its own methods
        // are static and take the value first. An override also stays a
        // method of the boxed class, which is the one Java can name.
        let value = self
            .receiver_value(site)
            .filter(|_| !f.modifiers.contains(Modifiers::OVERRIDE));
        let mut recorded_names = Vec::new();
        if let Some(mut jvm) = base_jvm.clone() {
            self.mangle(
                &mut jvm,
                Signature {
                    params: written.iter(),
                    result: return_for_mangle,
                    suspend,
                    of_value: value.is_some(),
                },
                module_suffix.as_deref(),
            );
            projected.name = Name::new(jvm.name.as_str());
            recorded_names.push(jvm);
        }

        let written_policy = WildcardPolicy::written(&f.annotations).or(self.wildcards);
        let method_policy = written_policy.unwrap_or(WildcardPolicy::Parameter);
        let return_policy = written_policy.unwrap_or(WildcardPolicy::Return);
        let overloads = overload_params(written, &f.annotations);
        projected.params = self.params(written, method_policy);
        projected.receiver_type = None;
        projected.context_params = Box::default();
        projected.return_type = match &f.return_type {
            Some(t) => Some(self.result(t, Position::Return, return_policy, || {
                f.modifiers.contains(Modifiers::OVERRIDE)
                    && (self.boxed)(&kotlin.loc, &Overriding::of_function(f))
            })),
            None if f.has_expression_body => None,
            None => Some(TypeRef::Primitive(PrimitiveType::Void)),
        };
        // A `suspend` function takes a trailing continuation of its result
        // and returns `Object`, the result or the suspension marker, as
        // micronaut's `KotlinInterceptedMethodImpl` calls one from Java.
        if suspend {
            projected.params = self.suspend_params(&projected.params, f, method_policy);
            projected.return_type = Some(named(&["java", "lang"], "Object", Box::new([])));
        }
        for params in overloads {
            let mut copy = projected.clone();
            // An overload calls the function it is made of, which a subclass
            // overrides instead.
            copy.modifiers |= Modifiers::FINAL;
            if let Some(mut jvm) = base_jvm.clone() {
                self.mangle(
                    &mut jvm,
                    Signature {
                        params: params.iter(),
                        result: return_for_mangle,
                        suspend,
                        of_value: value.is_some(),
                    },
                    module_suffix.as_deref(),
                );
                copy.name = Name::new(jvm.name.as_str());
                if !recorded_names.iter().any(|seen| seen.name == jvm.name) {
                    recorded_names.push(jvm);
                }
            }
            copy.params = self.params(&params, method_policy);
            if suspend {
                copy.params = self.suspend_params(&copy.params, f, method_policy);
            }
            if let Some(value) = &value {
                take_value(&mut copy, value);
            }
            members.append(MemberItem::Method(copy), kotlin.clone());
        }
        if let Some(value) = &value {
            take_value(&mut projected, value);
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
        policy: WildcardPolicy,
    ) -> Box<[ParamItem]> {
        let result = match &f.return_type {
            Some(t) => t.clone(),
            None if f.has_expression_body => TypeRef::Wildcard { bound: None },
            None => named(&["kotlin"], "Unit", Box::new([])),
        };
        let continuation = ParamItem {
            name: Name::new("$completion"),
            type_ref: self
                .types
                .continuation(&result, policy, &self.mapping_scope()),
            has_default: false,
            annotations: Box::new([]),
            modifiers: Modifiers::EMPTY,
        };
        params.iter().cloned().chain([continuation]).collect()
    }

    /// Kotlin hashes the unerased signature before appending the module
    /// suffix. An explicit JVM name replaces both transformations.
    pub(super) fn mangle<'t>(
        &self,
        jvm: &mut jvm_names::JvmName,
        signature: Signature<'t, impl Iterator<Item = &'t ParamItem>>,
        module: Option<&str>,
    ) {
        if jvm.pinned {
            return;
        }
        let scope = self.mapping_scope();
        let hash = self.types.classifiers.suffix(
            &scope,
            signature.params,
            signature.result,
            signature.suspend,
        );
        let hash = hash
            .as_deref()
            .or(signature.of_value.then_some(VALUE_METHOD));
        jvm_names::mangle(jvm, hash, module);
    }

    /// The parameter for the value that a method of the value class `site`
    /// takes, `None` in any other class.
    pub(super) fn receiver_value(&self, site: Site<'_>) -> Option<ParamItem> {
        let class = site
            .class
            .filter(|class| class.modifiers.is_value_class())?;
        let mut ty = self.class_type(&self.class_scope);
        if let TypeRef::Named { type_args, .. } = &mut ty {
            *type_args = class
                .type_params
                .iter()
                .map(|tp| named(&[], tp.name.as_str(), Box::default()))
                .collect();
        }
        Some(ParamItem {
            name: Name::new("arg0"),
            type_ref: self.map_type(&ty, Position::Top, WildcardPolicy::Parameter),
            has_default: false,
            annotations: Box::default(),
            modifiers: Modifiers::EMPTY,
        })
    }

    /// The JVM visibility of a constructor of `class` with the parameters
    /// `params`. One that takes a value class is private beside a synthetic
    /// one, for a constructor has no name to mangle; so are all of a sealed
    /// class, of an enum and of a value class, whose own takes no value.
    pub(super) fn constructor_visibility(
        &self,
        class: &ClassItem,
        constructor: &ConstructorItem,
        params: &[ParamItem],
    ) -> Visibility {
        let takes_value = || {
            self.types
                .classifiers
                .suffix(&self.mapping_scope(), params.iter(), None, false)
                .is_some()
        };
        if class.modifiers.contains(Modifiers::SEALED)
            || class.modifiers.is_value_class()
            || class.kind == ClassKind::Enum
            || takes_value()
        {
            Visibility::Private
        } else {
            jvm_visibility(constructor.visibility)
        }
    }

    /// The names in scope where the projector maps a type now.
    pub(super) fn mapping_scope(&self) -> MappingScope<'_> {
        MappingScope {
            class_scope: &self.class_scope,
            in_header: self.in_header,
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

    /// The result type `t` of a method at `position`. A primitive is its
    /// wrapper in an override that `returns_object`. An unboxed value class
    /// stays unboxed there, as its name already tells the methods apart.
    pub(super) fn result(
        &self,
        t: &TypeRef,
        position: Position,
        policy: WildcardPolicy,
        returns_object: impl FnOnce() -> bool,
    ) -> TypeRef {
        let plain = self.map_type(t, position, policy);
        if !matches!(plain, TypeRef::Primitive(_)) {
            return plain;
        }
        let boxed = self.map_type(t, Position::Reference, policy);
        // `void` and a value class have a class of their own here.
        let is_wrapper = matches!(&boxed, TypeRef::Named { qualifier, .. }
            if qualifier.first().is_some_and(|package| package.as_str() == "java"));
        if is_wrapper && returns_object() {
            boxed
        } else {
            plain
        }
    }

    pub(super) fn params(&self, params: &[ParamItem], policy: WildcardPolicy) -> Box<[ParamItem]> {
        params
            .iter()
            .map(|p| {
                let mut p = p.clone();
                let mapped = self.map_type(&p.type_ref, Position::Top, policy);
                // A Kotlin `vararg xs: Int` writes the element type, and the
                // JVM parameter is the array `int...`, as Java declares one.
                p.type_ref = if p.modifiers.contains(Modifiers::VARARG) {
                    array(mapped)
                } else {
                    mapped
                };
                p.has_default = false;
                p
            })
            .collect()
    }

    pub(super) fn type_params(&self, params: &[TypeParam]) -> Box<[TypeParam]> {
        params
            .iter()
            .map(|tp| {
                let mut tp = tp.clone();
                tp.bounds = tp
                    .bounds
                    .iter()
                    .map(|b| self.map_type(b, Position::Reference, WildcardPolicy::Always))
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

    pub(super) fn throws_from_iter<'a>(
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
                Some(self.map_type(&raw, Position::Reference, WildcardPolicy::Return))
            })
            .collect()
    }

    /// The parameterless constructor kotlinc adds to `class`, the class at
    /// `loc` projected as `members` so far, when every parameter of its
    /// primary constructor has a default (`JvmDefaultConstructorLowering`): an
    /// ordinary class that is not inner, sealed or a value class, whose
    /// primary constructor is neither private nor synthetic and which has no
    /// parameterless constructor yet, declared or from `@JvmOverloads`.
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
            || is_synthetic(&primary.annotations)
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

/// The private parameterless constructor of `class`, the class at `loc`
/// projected as `members`, where Java would otherwise read the public default
/// one: an object and a sealed class that declares none have it, and a class
/// with synthetic constructors alone has none Java can call.
pub(super) fn private_constructor(
    class: &ClassItem,
    loc: &ItemLoc,
    members: &Members,
) -> Option<(ConstructorItem, KotlinDecl)> {
    let is_constructor = |member: &MemberItem| matches!(member, MemberItem::Constructor(_));
    let has_own = match class.kind {
        ClassKind::Object | ClassKind::CompanionObject => false,
        ClassKind::Class => {
            !class.modifiers.contains(Modifiers::SEALED)
                && !class.members.iter().any(is_constructor)
        }
        _ => true,
    };
    let projected = members
        .slots
        .iter()
        .chain(members.appended.iter().map(|(member, _)| member))
        .any(is_constructor);
    if has_own || projected {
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
        {
            give_defaults(&mut c.params, defaults);
        }
    }
    class
}

/// Gives each of `params` that `defaults` marks a default. Declarations with
/// other numbers of parameters don't match.
fn give_defaults(params: &mut [ParamItem], defaults: &[bool]) {
    if params.len() == defaults.len() {
        for (param, &has_default) in params.iter_mut().zip(defaults) {
            param.has_default |= has_default;
        }
    }
}

/// A Kotlin visibility as the JVM writes it: `internal` is public.
pub(super) fn jvm_visibility(visibility: Visibility) -> Visibility {
    match visibility {
        Visibility::Internal => Visibility::Public,
        other => other,
    }
}

/// `modifiers` of a method that isn't final.
pub(super) fn without_final(modifiers: Modifiers) -> Modifiers {
    Modifiers(modifiers.0 & !Modifiers::FINAL.0)
}

/// Whether the JVM's class of `kind` is an interface, whose fields are public.
pub(super) fn is_interface(kind: ClassKind) -> bool {
    matches!(kind, ClassKind::Interface | ClassKind::AnnotationDecl)
}

/// Whether what has `annotations` is synthetic, which hides it from Java:
/// `@JvmSynthetic` asks for it, and `DeprecationLevel.HIDDEN` keeps a
/// declaration for compiled callers alone.
pub(super) fn is_synthetic(annotations: &[Annotation]) -> bool {
    has_annotation(annotations, "JvmSynthetic") || annotations.iter().any(is_hidden_deprecation)
}

/// Whether `annotation` is `@Deprecated` with the level `HIDDEN`, its third
/// parameter.
pub(super) fn is_hidden_deprecation(annotation: &Annotation) -> bool {
    annotation.simple_name_is("Deprecated")
        && annotation.arguments.iter().enumerate().any(|(index, arg)| {
            arg.name
                .as_ref()
                .map_or(index == 2, |name| name.as_str() == "level")
                && arg
                    .enum_constant
                    .as_ref()
                    .is_some_and(|level| level.as_str() == "HIDDEN")
        })
}

/// Makes `method` the static one of a value class, which takes `value` first.
pub(super) fn take_value(method: &mut FunctionItem, value: &ParamItem) {
    method.modifiers = without_final(method.modifiers) | Modifiers::STATIC | Modifiers::FINAL;
    method.params = std::iter::once(value.clone())
        .chain(std::mem::take(&mut method.params))
        .collect();
}

/// A parameter of the type `ty`, for a signature that is only hashed.
pub(super) fn unnamed(ty: &TypeRef) -> ParamItem {
    ParamItem {
        name: Name::new("value"),
        type_ref: ty.clone(),
        has_default: false,
        annotations: Box::default(),
        modifiers: Modifiers::EMPTY,
    }
}
