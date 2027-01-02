// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Shared type spelling and substitution for declarations and inserts.

use rustc_hash::{FxHashMap, FxHashSet};
use vlie_core::Language;
use vlie_declaration_index::ClassViewKey;
use vlie_item_tree::{PrimitiveType, TypeRef, WildcardBound};
use vlie_salsa::{Db, TypeId};
use vlie_type_model::{Nullability, Type, TypeArg, TypeKind};

/// The receiver prefix of a Kotlin function type or ordinary type.
pub fn receiver_text(ty: &TypeRef, text: &str) -> String {
    if matches!(
        ty.unannotated(),
        TypeRef::Function {
            nullable: Nullability::NotNull,
            ..
        }
    ) {
        format!("({text}).")
    } else {
        format!("{text}.")
    }
}

/// One overload as signature help shows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Signature {
    /// The whole signature, such as `twice(int n, int m)`.
    pub label: String,
    /// Each parameter's place in `label`, by byte offsets.
    pub parameters: Vec<(u32, u32)>,
    /// Whether the last parameter takes any number of arguments.
    pub variadic: bool,
    /// The index of the parameter that this overload passes the argument at
    /// the cursor to (REQ-8777), or `None` where no parameter takes it.
    pub active_parameter: Option<usize>,
    /// The doc comment, as CommonMark.
    pub documentation: Option<String>,
}

/// The parameterized type of `class` with its own type parameters applied.
pub fn declared_type<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    class: TypeId<'db>,
) -> Type<'db> {
    let own = (0..vlie_hir_queries::class_type_params(db, view, class).len())
        .filter_map(|index| u16::try_from(index).ok())
        .map(|index| {
            let kind = TypeKind::TypeParam {
                owner: class,
                index,
            };
            TypeArg::Invariant(Type::new(db, kind, Nullability::NotNull))
        })
        .collect();
    Type::new(
        db,
        TypeKind::Applied {
            base: class,
            args: own,
            outer: None,
        },
        Nullability::NotNull,
    )
}

/// The classes whose members a value of type `ty` carries: its own class,
/// its type parameter's upper bounds, `Any` for an unbounded one, and the
/// class Kotlin gives a type that names none.
pub fn member_classes<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    ty: Type<'db>,
) -> Vec<TypeId<'db>> {
    let mut classes = Vec::new();
    let mut pending = vec![ty];
    let mut seen = FxHashSet::default();
    while let Some(ty) = pending.pop() {
        db.unwind_if_revision_cancelled();
        if !seen.insert(ty) {
            continue;
        }
        let builtin =
            |name: &str| vlie_declaration_index::kotlin_builtin_type_id_in_view(db, view, name);
        let found = match ty.capture_upper_bound(db).kind(db) {
            TypeKind::Applied { base, .. } => Some(*base),
            TypeKind::Primitive(primitive) => builtin(primitive.kotlin_name()),
            TypeKind::IntegerLiteral(constant) => {
                builtin(if constant.unsigned { "UInt" } else { "Int" })
            }
            TypeKind::Unit => builtin("Unit"),
            TypeKind::Function { .. } => builtin("Any"),
            TypeKind::TypeParam { owner, index } => {
                let bounds: Vec<_> =
                    vlie_inference_bodies::declared_bounds_as_written(db, view, *owner, *index)
                        .into_iter()
                        .flatten()
                        .collect();
                if bounds.is_empty() {
                    builtin("Any")
                } else {
                    pending.extend(bounds.into_iter().rev());
                    None
                }
            }
            TypeKind::Flexible { lower, .. } => {
                pending.push(*lower);
                None
            }
            TypeKind::Intersection(parts) => {
                pending.extend(parts.iter().rev().copied());
                None
            }
            TypeKind::Array(_) => builtin("Array"),
            _ => None,
        };
        if let Some(tid) = found
            && !classes.contains(&tid)
        {
            classes.push(tid);
        }
    }
    classes
}

/// A type that stands for a type parameter, as written.
pub struct TypeArgument {
    /// The rendered type text.
    pub text: String,
    /// An unparenthesized function or intersection type that needs outer
    /// parentheses before a nullability marker.
    pub compound: bool,
}

impl TypeArgument {
    /// Render `ty` as a type argument.
    pub fn written(ty: &TypeRef, kotlin: bool) -> TypeArgument {
        TypeArgument {
            text: type_ref_text(ty, kotlin),
            compound: matches!(
                ty.unannotated(),
                TypeRef::Function {
                    nullable: vlie_type_model::Nullability::NotNull,
                    ..
                }
            ),
        }
    }
}

/// The type arguments that stand for type parameters, by the parameter's
/// name.
pub type TypeArguments = FxHashMap<String, TypeArgument>;

/// A declared type written with short names and without platform markers.
pub fn source_type_text(ty: &TypeRef, kotlin: bool) -> String {
    formatted_type(ty, kotlin, &TypeArguments::default(), None, false)
}

/// A declared type with short names and platform nullability.
pub fn type_ref_text(ty: &TypeRef, kotlin: bool) -> String {
    instantiated_text(ty, kotlin, &TypeArguments::default())
}

/// [`type_ref_text`], with each type parameter `arguments` names written as
/// its argument.
pub fn instantiated_text(ty: &TypeRef, kotlin: bool, arguments: &TypeArguments) -> String {
    formatted_type(ty, kotlin, arguments, None, true)
}

/// The type of a JVM signature in a generated library document, with enough
/// qualification to resolve names without source imports.
pub fn document_type(ty: &vlie_binary_declarations::TypeRef, kotlin: bool) -> String {
    formatted_type(
        &vlie_declaration_types::stub_type_ref_to_def_type_ref(ty),
        kotlin,
        &TypeArguments::default(),
        Some(""),
        false,
    )
}

/// Format `ty` for display or stub generation.
pub fn formatted_type(
    ty: &TypeRef,
    kotlin: bool,
    arguments: &TypeArguments,
    document_package: Option<&str>,
    platform: bool,
) -> String {
    let text = |ty: &TypeRef| formatted_type(ty, kotlin, arguments, document_package, platform);
    let suffix = |nullable| {
        if nullable == Nullability::Unknown && !platform {
            ""
        } else {
            nullability_suffix(nullable)
        }
    };
    let argument = |name: &str, nullable: vlie_type_model::Nullability| {
        arguments.get(name).map(|argument| {
            let out = &argument.text;
            if !kotlin || nullable == Nullability::NotNull {
                return out.clone();
            }
            let marker = suffix(nullable);
            if marker.is_empty() {
                return out.clone();
            }
            if argument.compound {
                return format!("({out}){marker}");
            }
            if out.ends_with('?') || out.ends_with(marker) {
                return out.clone();
            }
            let base = out.trim_end_matches('!');
            format!("{base}{marker}")
        })
    };
    // A generated Kotlin document is read as source, so its names are quoted.
    let spelled = |name: &str| {
        if kotlin && document_package.is_some() {
            kotlin_identifier(name)
        } else {
            name.to_owned()
        }
    };
    match ty {
        TypeRef::Named {
            name,
            type_args,
            nullable,
            qualifier,
            qualifier_args,
        } => {
            // A qualified name is a class, whatever its last segment.
            if type_args.is_empty()
                && qualifier.is_empty()
                && let Some(argument) = argument(name.as_str(), *nullable)
            {
                return argument;
            }
            let mut out = if kotlin && qualifier.iter().map(|p| p.as_str()).eq(["java", "lang"]) {
                match name.as_str() {
                    "Object" => "Any",
                    "Integer" => "Int",
                    "Character" => "Char",
                    other => other,
                }
                .to_owned()
            } else {
                spelled(name.as_str())
            };
            if let Some(package) = document_package
                && !qualifier.is_empty()
            {
                let qualified_name = qualifier
                    .iter()
                    .map(|p| p.as_str())
                    .collect::<Vec<_>>()
                    .join(".");
                let imported = qualified_name == package
                    || qualified_name == "java.lang"
                    || kotlin
                        && vlie_core::TargetPlatform::Jvm
                            .kotlin_imports()
                            .contains(&qualified_name.as_str());
                if !imported {
                    let mut prefix = String::new();
                    for (i, segment) in qualifier.iter().enumerate() {
                        prefix.push_str(&spelled(segment.as_str()));
                        if let Some(args) = qualifier_args.get(i).filter(|args| !args.is_empty()) {
                            prefix.push('<');
                            prefix.push_str(&args.iter().map(&text).collect::<Vec<_>>().join(", "));
                            prefix.push('>');
                        }
                        prefix.push('.');
                    }
                    out.insert_str(0, &prefix);
                }
            }
            if !type_args.is_empty() {
                let args: Vec<String> = type_args.iter().map(&text).collect();
                out.push('<');
                out.push_str(&args.join(", "));
                out.push('>');
            }
            if kotlin {
                out.push_str(suffix(*nullable));
            }
            out
        }
        TypeRef::TypeVariable { name, nullable } => {
            if let Some(argument) = argument(name.as_str(), *nullable) {
                return argument;
            }
            let mut out = spelled(name.as_str());
            if kotlin {
                out.push_str(suffix(*nullable));
            }
            out
        }
        TypeRef::Array { element, nullable } => {
            if kotlin {
                let suffix = suffix(*nullable);
                if let TypeRef::Primitive(p) = element.unannotated() {
                    format!("{}Array{suffix}", primitive_text(*p, true))
                } else {
                    format!("Array<{}>{suffix}", text(element))
                }
            } else {
                format!("{}[]", text(element))
            }
        }
        TypeRef::Primitive(p) => primitive_text(*p, kotlin).to_owned(),
        TypeRef::Function {
            context,
            receiver,
            params,
            ret,
            nullable,
            suspend,
            ..
        } => {
            let params: Vec<String> = params.iter().map(&text).collect();
            let receiver = receiver
                .as_ref()
                .map(|r| receiver_text(r, &text(r)))
                .unwrap_or_default();
            let modifier = if *suspend { "suspend " } else { "" };
            let context = if context.is_empty() {
                String::new()
            } else {
                format!(
                    "context({}) ",
                    context.iter().map(&text).collect::<Vec<_>>().join(", ")
                )
            };
            let out = format!(
                "{modifier}{context}{receiver}({}) -> {}",
                params.join(", "),
                text(ret)
            );
            // `(A) -> B?` returns a nullable type; the function takes parentheses.
            if kotlin && *nullable != Nullability::NotNull {
                format!("({out}){}", suffix(*nullable))
            } else {
                out
            }
        }
        TypeRef::Wildcard { bound } => match (bound, kotlin) {
            (None, true) => "*".to_owned(),
            (None, false) => "?".to_owned(),
            (Some((WildcardBound::Extends, t)), true) => {
                format!("out {}", text(t))
            }
            (Some((WildcardBound::Extends, t)), false) => {
                format!("? extends {}", text(t))
            }
            (Some((_, t)), true) => format!("in {}", text(t)),
            (Some((_, t)), false) => format!("? super {}", text(t)),
        },
        TypeRef::Annotated { inner, .. } => text(inner),
        TypeRef::DefinitelyNonNull(inner) => format!("{} & Any", text(inner)),
        TypeRef::Intersection(parts) => parts.iter().map(&text).collect::<Vec<_>>().join(" & "),
        // Generated documents must remain syntactically readable even if
        // metadata has no declaration type. Hover still marks it unknown.
        TypeRef::Error => match (document_package, kotlin) {
            (Some(_), true) => "Any".to_owned(),
            (Some(_), false) => "Object".to_owned(),
            (None, _) => "?".to_owned(),
        },
    }
}

fn primitive_text(p: PrimitiveType, kotlin: bool) -> &'static str {
    match (p, kotlin) {
        (PrimitiveType::Boolean, false) => "boolean",
        (PrimitiveType::Byte, false) => "byte",
        (PrimitiveType::Short, false) => "short",
        (PrimitiveType::Int, false) => "int",
        (PrimitiveType::Long, false) => "long",
        (PrimitiveType::Float, false) => "float",
        (PrimitiveType::Double, false) => "double",
        (PrimitiveType::Char, false) => "char",
        (PrimitiveType::Void, false) => "void",
        (PrimitiveType::Boolean, true) => "Boolean",
        (PrimitiveType::Byte, true) => "Byte",
        (PrimitiveType::Short, true) => "Short",
        (PrimitiveType::Int, true) => "Int",
        (PrimitiveType::Long, true) => "Long",
        (PrimitiveType::Float, true) => "Float",
        (PrimitiveType::Double, true) => "Double",
        (PrimitiveType::Char, true) => "Char",
        (PrimitiveType::Void, true) => "Unit",
    }
}

/// `name` as Kotlin writes it: in backticks where it is a hard keyword or
/// holds a character an identifier cannot.
pub fn kotlin_identifier(name: &str) -> String {
    // A name of underscores alone is shown as it stands, for a parameter that
    // has no name of its own.
    let unnamed = !name.is_empty() && name.chars().all(|c| c == '_');
    let plain = unnamed || crate::identifier::is_plain_identifier(name, Language::Kotlin);
    if plain {
        name.to_owned()
    } else {
        format!("`{name}`")
    }
}

fn nullability_suffix(nullable: Nullability) -> &'static str {
    match nullable {
        Nullability::Nullable => "?",
        Nullability::Unknown => "!",
        Nullability::NotNull => "",
    }
}
