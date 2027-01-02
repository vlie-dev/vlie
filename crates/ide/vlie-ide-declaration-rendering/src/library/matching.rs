// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Which declaration of a document a compiled member is the compiled form of.

use rustc_hash::FxHashMap;
use vlie_binary_declarations::kotlin_model::KotlinValueParameter;
use vlie_binary_declarations::{
    KotlinClassifier, KotlinMemberInfo, KotlinType, MemberKind, MemberStub,
};
use vlie_core::Language;
use vlie_item_tree::{
    CONSTRUCTOR_NAME, ClassItem, ConstructorItem, EnumConstantItem, FieldItem, FileAstId,
    FunctionItem, Item, ItemTree, MemberItem, ParamItem, PropertyItem, TypeParam, TypeRef,
};

use super::render::matches_kotlin_type;

/// A declaration a compiled member can come from.
#[derive(Copy, Clone)]
pub(super) enum Declaration<'a> {
    Function(&'a FunctionItem),
    Property(&'a PropertyItem),
    Constructor(&'a ConstructorItem),
    Field(&'a FieldItem),
    EnumConstant(&'a EnumConstantItem),
}

impl<'a> Declaration<'a> {
    fn of_member(item: &'a MemberItem) -> Option<Self> {
        Some(match item {
            MemberItem::Method(f) => Self::Function(f),
            MemberItem::Property(p) => Self::Property(p),
            MemberItem::Constructor(c) => Self::Constructor(c),
            MemberItem::Field(f) => Self::Field(f),
            MemberItem::EnumConstant(e) => Self::EnumConstant(e),
            MemberItem::Nested(_) | MemberItem::TypeAlias(_) | MemberItem::Initializer(_) => {
                return None;
            }
        })
    }

    pub(super) fn ast_id(self) -> FileAstId {
        match self {
            Self::Function(f) => f.ast_id,
            Self::Property(p) => p.ast_id,
            Self::Constructor(c) => c.ast_id,
            Self::Field(f) => f.ast_id,
            Self::EnumConstant(e) => e.ast_id,
        }
    }

    fn name(self) -> &'a str {
        match self {
            Self::Function(f) => f.name.as_str(),
            Self::Property(p) => p.name.as_str(),
            Self::Constructor(_) => CONSTRUCTOR_NAME,
            Self::Field(f) => f.name.as_str(),
            Self::EnumConstant(e) => e.name.as_str(),
        }
    }

    /// The value parameters and the type parameters of a callable.
    pub(super) fn callable(self) -> Option<(&'a [ParamItem], &'a [TypeParam])> {
        match self {
            Self::Function(f) => Some((&f.params, &f.type_params)),
            Self::Constructor(c) => Some((&c.params, &c.type_params)),
            Self::Property(_) | Self::Field(_) | Self::EnumConstant(_) => None,
        }
    }
}

/// The declarations of one class or of one Kotlin file's top level by name,
/// so finding those of all its members reads each only once.
pub(super) struct Declarations<'a> {
    by_name: FxHashMap<&'a str, Vec<Declaration<'a>>>,
    class_params: &'a [TypeParam],
    from_source: bool,
    language: Language,
    document_package: Option<smol_str::SmolStr>,
}

impl<'a> Declarations<'a> {
    /// The declarations of `class` in a document that is its source, or that
    /// the renderer wrote.
    pub(super) fn of_class(
        class: &'a ClassItem,
        from_source: bool,
        language: Language,
        package: Option<smol_str::SmolStr>,
    ) -> Self {
        let members = class.members.iter().filter_map(Declaration::of_member);
        Self::new(members, &class.type_params, from_source, language, package)
    }

    /// The top-level functions and properties of the source file `tree`.
    pub(super) fn of_file(tree: &'a ItemTree, language: Language) -> Self {
        let items = tree.items.iter().filter_map(|item| match item {
            Item::Function(f) => Some(Declaration::Function(f)),
            Item::Property(p) => Some(Declaration::Property(p)),
            _ => None,
        });
        Self::new(items, &[], true, language, None)
    }

    fn new(
        declarations: impl Iterator<Item = Declaration<'a>>,
        class_params: &'a [TypeParam],
        from_source: bool,
        language: Language,
        document_package: Option<smol_str::SmolStr>,
    ) -> Self {
        let mut by_name: FxHashMap<&str, Vec<Declaration<'_>>> = FxHashMap::default();
        for declaration in declarations {
            by_name
                .entry(declaration.name())
                .or_default()
                .push(declaration);
        }
        Self {
            by_name,
            class_params,
            from_source,
            language,
            document_package,
        }
    }

    fn named(&self, name: &str) -> impl Iterator<Item = Declaration<'a>> + Clone {
        self.by_name.get(name).into_iter().flatten().copied()
    }

    /// The declaration `member` is the compiled form of, matched by its
    /// Kotlin metadata, or by the class file's own names and types in Java
    /// and for a member without metadata. `None` when several fit.
    pub(super) fn of(&self, member: &MemberStub) -> Option<Declaration<'a>> {
        // The renderer writes a Java document from the class file alone.
        if (self.from_source || self.language == Language::Kotlin)
            && let Some(info) = &member.kotlin_info
            && let Some(found) = self.of_metadata(info)
        {
            return found;
        }
        match member.kind {
            MemberKind::Method { .. } | MemberKind::Constructor { .. } => self.overload(member),
            MemberKind::Field { .. } | MemberKind::EnumConstant | MemberKind::Property { .. } => {
                unique(
                    self.named(&member.name)
                        .filter(|found| match (found, &member.kind) {
                            (Declaration::Field(_), kind) => {
                                matches!(kind, MemberKind::Field { .. })
                            }
                            (Declaration::EnumConstant(_), kind) => {
                                matches!(kind, MemberKind::EnumConstant)
                            }
                            (Declaration::Property(_), kind) => {
                                matches!(kind, MemberKind::Property { .. })
                            }
                            _ => false,
                        }),
                )
            }
        }
    }

    /// The declaration the metadata `info` describes. The outer option is
    /// empty for metadata that describes no declaration of its own.
    fn of_metadata(&self, info: &KotlinMemberInfo) -> Option<Option<Declaration<'a>>> {
        let package = self.document_package.as_deref();
        Some(match info {
            KotlinMemberInfo::Function(function) => {
                unique(self.named(&function.name).filter(|found| {
                    matches!(found, Declaration::Function(f)
                    if kotlin_parameters_match(
                        &f.params,
                        &function.value_parameters,
                        package,
                    ) && kotlin_parameters_match(
                        &f.context_params,
                        &function.context_parameters,
                        package,
                    ) && receiver_matches(
                        f.receiver_type.as_ref(),
                        function.receiver.as_ref(),
                        package,
                    ))
                }))
            }
            KotlinMemberInfo::Constructor(constructor) => {
                unique(self.named(CONSTRUCTOR_NAME).filter(|found| {
                    matches!(found, Declaration::Constructor(c)
                    if kotlin_parameters_match(
                        &c.params,
                        &constructor.value_parameters,
                        package,
                    ))
                }))
            }
            KotlinMemberInfo::Property(property) => {
                unique(self.named(&property.name).filter(|found| {
                    matches!(found, Declaration::Property(p)
                    if receiver_matches(
                        p.receiver_type.as_ref(),
                        property.receiver.as_ref(),
                        package,
                    ) && kotlin_parameters_match(
                        &p.context_params,
                        &property.context_parameters,
                        package,
                    ))
                }))
            }
            _ => return None,
        })
    }

    /// The function or constructor of the name and arity of `member`, and
    /// where several share both, the one whose parameter types are its own.
    fn overload(&self, member: &MemberStub) -> Option<Declaration<'a>> {
        let constructor = matches!(member.kind, MemberKind::Constructor { .. });
        let name = if constructor {
            CONSTRUCTOR_NAME
        } else {
            member.name.as_str()
        };
        let arity = member.signature.param_types.len();
        let mut candidates = self.named(name).filter(|found| {
            matches!(found, Declaration::Constructor(_)) == constructor
                && found
                    .callable()
                    .is_some_and(|(params, _)| params.len() == arity)
        });
        let first = candidates.next()?;
        let Some(second) = candidates.next() else {
            return Some(first);
        };
        let overloads: Vec<_> = [first, second].into_iter().chain(candidates).collect();
        // The Signature attribute retains type variables; a descriptor alone
        // erases them, so a variable fits any type when nothing fits exactly.
        let fits = |loose: bool| {
            overloads
                .iter()
                .copied()
                .filter(move |found| self.parameters_fit(*found, member, loose))
        };
        if fits(false).next().is_some() {
            unique(fits(false))
        } else {
            unique(fits(true))
        }
    }

    fn parameters_fit(&self, found: Declaration<'_>, member: &MemberStub, loose: bool) -> bool {
        let Some((params, own)) = found.callable() else {
            return false;
        };
        let kotlin = self.language == Language::Kotlin;
        let variable = |written: &str| {
            let name = written.trim_end_matches("[]");
            own.iter()
                .chain(self.class_params)
                .any(|p| p.name.as_str() == name)
        };
        params
            .iter()
            .zip(member.signature.param_types.iter())
            .all(|(param, ty)| {
                let (written, same) = if kotlin && self.from_source {
                    let mut written = jvm_source_type_name(&param.type_ref);
                    if param.modifiers.contains(vlie_item_tree::Modifiers::VARARG)
                        && !written.ends_with("[]")
                    {
                        written.push_str("[]");
                    }
                    let same = written == jvm_stub_type_name(ty);
                    (written, same)
                } else {
                    let written = source_type_name(&param.type_ref);
                    let same = if kotlin {
                        matches_kotlin_type(&param.type_ref, ty)
                    } else {
                        written == stub_type_name(ty)
                            && qualified_java_type_matches(&param.type_ref, ty)
                    };
                    (written, same)
                };
                same || (loose && variable(&written))
            })
    }
}

/// The one item of `matches`, or `None` when it has none or several.
pub(super) fn unique<T>(mut matches: impl Iterator<Item = T>) -> Option<T> {
    let first = matches.next()?;
    matches.next().is_none().then_some(first)
}

fn receiver_matches(
    written: Option<&TypeRef>,
    metadata: Option<&KotlinType>,
    package: Option<&str>,
) -> bool {
    match (written, metadata) {
        (Some(written), Some(ty)) => declaration_type_matches(written, ty, package),
        (None, None) => true,
        _ => false,
    }
}

fn kotlin_parameters_match(
    written: &[vlie_item_tree::ParamItem],
    metadata: &[KotlinValueParameter],
    package: Option<&str>,
) -> bool {
    written.len() == metadata.len()
        && written.iter().zip(metadata).all(|(param, meta)| {
            param.name.as_str() == meta.name.as_str()
                && param.modifiers.contains(vlie_item_tree::Modifiers::VARARG)
                    == meta.vararg_element_type.is_some()
                && declaration_type_matches(
                    &param.type_ref,
                    meta.vararg_element_type.as_ref().unwrap_or(&meta.ty),
                    package,
                )
        })
}

fn declaration_type_matches(
    written: &TypeRef,
    metadata: &KotlinType,
    package: Option<&str>,
) -> bool {
    if let Some(package) = package {
        let decoded = vlie_declaration_types::kotlin_metadata_type_ref(metadata);
        let text = |ty: &TypeRef| {
            vlie_ide_symbol_queries::type_text::formatted_type(
                ty,
                true,
                &Default::default(),
                Some(package),
                false,
            )
        };
        text(written) == text(&decoded)
    } else {
        kotlin_type_matches(written, metadata)
    }
}

/// The simple name of the class or type parameter metadata names. A raw
/// Kotlin ClassId distinguishes literal dollar letters from nested classes.
fn metadata_simple_name(ty: &KotlinType) -> Option<&str> {
    match &ty.classifier {
        KotlinClassifier::Class(name) | KotlinClassifier::TypeAlias(name) => {
            if let Some(raw) = ty.raw_class_id() {
                vlie_declaration_types::decode_raw_class_id(raw)?.1.pop()
            } else {
                name.rsplit(['.', '$']).next()
            }
        }
        KotlinClassifier::TypeParameter { name, .. } => Some(name.as_str()),
        KotlinClassifier::Unresolved => None,
    }
}

/// A source name agrees with the class or type variable metadata names. A
/// written qualifier must be a suffix of the full class path: importing an
/// outer class permits `Outer.Inner`, but `first.Value` and `second.Value`
/// refer to distinct classes.
pub(super) fn metadata_name_matches(
    name: &str,
    qualifier: &[vlie_item_tree::Name],
    ty: &KotlinType,
) -> bool {
    if metadata_simple_name(ty) != Some(name) {
        return false;
    }
    if qualifier.is_empty() {
        return true;
    }
    if let Some(raw) = ty.raw_class_id() {
        let Some((package, mut classes)) = vlie_declaration_types::decode_raw_class_id(raw) else {
            return false;
        };
        classes.pop();
        return qualifier
            .iter()
            .rev()
            .map(vlie_item_tree::Name::as_str)
            .eq(package
                .into_iter()
                .chain(classes)
                .rev()
                .take(qualifier.len()));
    }
    match &ty.classifier {
        KotlinClassifier::Class(path) | KotlinClassifier::TypeAlias(path) => qualifier
            .iter()
            .rev()
            .map(vlie_item_tree::Name::as_str)
            .eq(path.rsplit(['.', '$']).skip(1).take(qualifier.len())),
        _ => false,
    }
}

fn kotlin_type_matches(written: &TypeRef, metadata: &KotlinType) -> bool {
    let written = written.unannotated();
    let written = match written {
        TypeRef::DefinitelyNonNull(inner) => inner.unannotated(),
        other => other,
    };
    let function_class = written.function_class();
    let written = function_class.as_ref().unwrap_or(written);
    let name = match written {
        TypeRef::Primitive(_) => crate::render::type_ref_text(written, true),
        _ => source_type_name(written),
    };
    [Some(metadata), metadata.abbreviation.as_deref()]
        .into_iter()
        .flatten()
        .any(|ty| {
            let same = match written {
                TypeRef::Named {
                    name, qualifier, ..
                } => metadata_name_matches(name.as_str(), qualifier, ty),
                _ => metadata_simple_name(ty) == Some(name.as_str()),
            };
            same || (ty.suspend
                && metadata_simple_name(ty)
                    .is_some_and(|classifier| suspend_function_matches(&name, classifier, ty)))
        })
}

/// A Java source qualification distinguishes otherwise equal erased simple
/// names. The array dimensions were already matched by the caller.
fn qualified_java_type_matches(
    written: &TypeRef,
    stub: &vlie_binary_declarations::TypeRef,
) -> bool {
    let mut written = written.unannotated();
    while let TypeRef::Array { element, .. } = written {
        written = element.unannotated();
    }
    let mut stub = stub;
    while let vlie_binary_declarations::TypeRef::Array { inner, .. } = stub {
        stub = inner;
    }
    let TypeRef::Named { qualifier, .. } = written else {
        return true;
    };
    if qualifier.is_empty() {
        return true;
    }
    let (vlie_binary_declarations::TypeRef::Single(path)
    | vlie_binary_declarations::TypeRef::Generic { base: path, .. }) = stub
    else {
        return false;
    };
    qualifier
        .iter()
        .rev()
        .map(vlie_item_tree::Name::as_str)
        .eq(path.rsplit(['.', '$']).skip(1).take(qualifier.len()))
}

/// Kotlin metadata denotes suspend functions as FunctionN with one additional
/// continuation argument, while the written suspend function class omits it.
fn suspend_function_matches(written: &str, classifier: &str, ty: &KotlinType) -> bool {
    use vlie_binary_declarations::kotlin_model::parse_canonical_arity;
    let Some(arity) = written
        .strip_prefix("SuspendFunction")
        .and_then(parse_canonical_arity)
    else {
        return false;
    };
    let Some(encoded) = classifier
        .strip_prefix("Function")
        .and_then(parse_canonical_arity)
    else {
        return false;
    };
    let continuation = ty.arguments.iter().rev().nth(1).is_some_and(|argument| {
        matches!(argument, vlie_binary_declarations::KotlinTypeProjection::Type { ty, .. } if ty.class_name() == Some("kotlin.coroutines.Continuation"))
    });
    if continuation {
        arity.checked_add(1) == Some(encoded)
    } else {
        arity == encoded
    }
}

/// The simple name of a stub type, erased, with `[]` for each array
/// dimension: `Supplier` for `java.util.function.Supplier<T>`.
fn stub_type_name(ty: &vlie_binary_declarations::TypeRef) -> String {
    use vlie_binary_declarations::TypeRef as T;
    let simple = |name: &str| name.rsplit(['.', '$']).next().unwrap_or(name).to_owned();
    match ty {
        T::Single(name) | T::TypeVariable(name) | T::Generic { base: name, .. } => simple(name),
        T::Array { inner, dims } => {
            format!(
                "{}{}",
                stub_type_name(inner),
                "[]".repeat(usize::from(*dims))
            )
        }
    }
}

/// The simple name of a declared type, erased, with `[]` for each array
/// dimension.
fn source_type_name(ty: &TypeRef) -> String {
    match ty.unannotated() {
        TypeRef::Named { name, .. } => name.to_string(),
        TypeRef::Array { element, .. } => {
            format!("{}[]", source_type_name(element))
        }
        primitive @ TypeRef::Primitive(_) => crate::render::type_ref_text(primitive, false),
        _ => String::new(),
    }
}

/// [`stub_type_name`] with the names Kotlin's own classes have in the JVM.
fn jvm_stub_type_name(ty: &vlie_binary_declarations::TypeRef) -> String {
    use vlie_binary_declarations::{TypeArg, TypeRef as T};
    let simple = |name: &str| {
        let simple = name.rsplit(['.', '$']).next().unwrap_or(name);
        if name.starts_with("kotlin.") {
            kotlin_type_name(simple, false)
        } else {
            simple.to_owned()
        }
    };
    match ty {
        T::Generic { base, args, .. } if base == "kotlin.Array" => {
            let element = args.first().and_then(|arg| match arg {
                TypeArg::Type(t) | TypeArg::Wildcard { bound: Some(t) } => Some(t),
                _ => None,
            });
            format!(
                "{}[]",
                element.map_or_else(
                    || "Object".to_owned(),
                    |ty| boxed_name(&jvm_stub_type_name(ty)).to_owned()
                )
            )
        }
        T::Single(name) | T::TypeVariable(name) | T::Generic { base: name, .. } => simple(name),
        T::Array { inner, dims } => format!(
            "{}{}",
            jvm_stub_type_name(inner),
            "[]".repeat(usize::from(*dims))
        ),
    }
}

/// The simple name of a type a Kotlin source declares, in its JVM spelling.
fn jvm_source_type_name(ty: &TypeRef) -> String {
    use TypeRef as T;
    match ty.unannotated() {
        T::Named {
            name, type_args, ..
        } if name.as_str() == "Array" => {
            let element = type_args
                .first()
                .map_or_else(|| "Object".to_owned(), jvm_source_type_name);
            format!("{}[]", boxed_name(&element))
        }
        T::Named { name, nullable, .. } => kotlin_type_name(
            name.as_str(),
            *nullable == vlie_type_model::Nullability::Nullable,
        ),
        T::TypeVariable { name, .. } => name.to_string(),
        T::Array { element, .. } => format!("{}[]", jvm_source_type_name(element)),
        T::DefinitelyNonNull(inner) => jvm_source_type_name(inner),
        T::Wildcard {
            bound: Some((_, inner)),
        } => jvm_source_type_name(inner),
        T::Wildcard { bound: None } => "Object".to_owned(),
        T::Function {
            context,
            receiver,
            params,
            suspend,
            ..
        } => format!(
            "Function{}",
            context.len() + usize::from(receiver.is_some()) + params.len() + usize::from(*suspend)
        ),
        primitive @ T::Primitive(_) => crate::render::type_ref_text(primitive, false),
        _ => String::new(),
    }
}

fn kotlin_type_name(name: &str, nullable: bool) -> String {
    if let Some(primitive) = name
        .strip_suffix("Array")
        .filter(|p| crate::moniker::kotlin_primitive(p).is_some())
    {
        return format!("{}[]", kotlin_type_name(primitive, false));
    }
    if let Some((_, boxed)) = crate::moniker::kotlin_primitive(name) {
        return if nullable {
            boxed.to_owned()
        } else {
            name.to_ascii_lowercase()
        };
    }
    match name {
        "Any" => "Object".to_owned(),
        "MutableList"
        | "MutableSet"
        | "MutableMap"
        | "MutableCollection"
        | "MutableIterable"
        | "MutableIterator"
        | "MutableListIterator" => name.trim_start_matches("Mutable").to_owned(),
        _ => name.to_owned(),
    }
}

fn boxed_name(name: &str) -> &str {
    match name {
        "boolean" => "Boolean",
        "byte" => "Byte",
        "short" => "Short",
        "int" => "Integer",
        "long" => "Long",
        "float" => "Float",
        "double" => "Double",
        "char" => "Character",
        _ => name,
    }
}
