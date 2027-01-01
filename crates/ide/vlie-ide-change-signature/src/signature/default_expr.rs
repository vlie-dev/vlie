// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The default argument expression of an added parameter: what its names
//! mean in the declaring class, its type, and its text at a caller, which
//! writes each type and static member so that it means the same there.

use rowan::WalkEvent;
use smol_str::{SmolStr, format_smolstr};
use vlie_core::Language;
use vlie_diagnostics::{Diagnostic, DiagnosticKind, Severity};
use vlie_inference_bodies::DetachedArgument;
use vlie_parse_queries::{AstNode, ParseMode, SyntaxNode};
use vlie_salsa::{Db, SourceFile, TypeId};
use vlie_syntax_kind::SyntaxKind::{ARG_LIST, LAMBDA_EXPR, METHOD_REF_EXPR};
use vlie_type_model::{Nullability, PrimitiveType, Type, TypeKind};

use super::default_kotlin::KotlinDefault;
use super::default_place::Needs;
use super::default_reader::Reader;
use super::family::FamilyMember;
use crate::implementation::class_of;
use crate::refactor::change_signature::Refusal;
use crate::refactor::types::{Slot, TypeSyntax, TypeWriter};

/// A checked default argument expression.
#[derive(Clone, Debug)]
pub(super) struct ResolvedDefault<'db> {
    /// The Java text, with the types it names left to each caller.
    java: Vec<Part<'db>>,
    kotlin: KotlinDefault<'db>,
    needs: Needs<'db>,
    /// The checked exceptions that evaluating it throws, which a caller has
    /// to handle.
    pub(super) thrown: Vec<Type<'db>>,
    /// Its type, or `None` where only the call it stands in decides it.
    pub(super) ty: Option<Type<'db>>,
}

/// A part of the Java text.
#[derive(Clone, Debug)]
pub(super) enum Part<'db> {
    Text(SmolStr),
    Type(Type<'db>),
}

pub(super) fn refused(reason: SmolStr) -> Refusal {
    Refusal::InvalidOption(reason)
}

pub(super) fn applied<'db>(db: &'db dyn Db, base: TypeId<'db>) -> Type<'db> {
    let kind = TypeKind::Applied {
        base,
        args: Box::new([]),
        outer: None,
    };
    Type::new(db, kind, Nullability::NotNull)
}

pub(super) fn as_primitive<'db>(db: &'db dyn Db, ty: Type<'db>) -> Option<PrimitiveType> {
    match ty.kind(db) {
        TypeKind::Primitive(kind) => Some(*kind),
        _ => None,
    }
}

/// How deeply a default expression may nest. [`Reader`] calls itself for each
/// level, and the operators of a long sum nest one in another.
const MOST_LEVELS: usize = 128;

/// How deeply the nodes in `node` nest.
fn levels(node: &SyntaxNode) -> usize {
    let mut level = 0;
    let mut most = 0;
    for event in node.preorder() {
        match event {
            WalkEvent::Enter(_) => {
                level += 1;
                most = most.max(level);
            }
            WalkEvent::Leave(_) => level -= 1,
        }
    }
    most
}

impl<'db> ResolvedDefault<'db> {
    /// Parses `raw` and infers it in the class of `primary` as an argument
    /// for a parameter of the type `expected` (JLS 5.3).
    ///
    /// # Errors
    /// Returns [`Refusal::InvalidOption`] when `raw` isn't a single
    /// expression, doesn't compile there, can't be checked completely, or
    /// names something that no caller can name.
    pub(super) fn parse_and_check(
        db: &'db dyn Db,
        primary: &FamilyMember<'db>,
        raw: &str,
        expected: Type<'db>,
    ) -> Result<Self, Refusal> {
        let text = raw.trim();
        if text.is_empty() {
            return Err(refused(SmolStr::new_static(
                "default argument expression must not be empty",
            )));
        }
        let invalid = || refused(format_smolstr!("invalid default expression `{text}`"));
        let probe = format!("class Probe {{ void m() {{ f({text}); }} }}\n");
        let parse =
            vlie_parse_queries::parse_text("Probe.java", &probe, Language::Java, ParseMode::Full);
        if !parse.errors.is_empty() {
            return Err(invalid());
        }
        let list = parse
            .cst()
            .descendants()
            .find(|n| n.kind() == ARG_LIST)
            .ok_or_else(invalid)?;
        let args: Vec<_> = list.children().collect();
        let [node] = args.as_slice() else {
            return Err(refused(format_smolstr!(
                "default value `{text}` must be a single expression"
            )));
        };
        if node.text().to_string().trim() != text {
            return Err(invalid());
        }
        if levels(node) > MOST_LEVELS {
            return Err(refused(SmolStr::new_static(
                "the default expression nests too deeply; write a static field or call for it",
            )));
        }
        let unchecked = || {
            refused(format_smolstr!(
                "default expression `{text}` can't be checked; write a constant, a static field \
                 or call, or a constructor call"
            ))
        };
        let func = vlie_inference_bodies::member_function(db, primary.view, primary.member)
            .ok_or(Refusal::SyntaxError)?;
        let lowered = vlie_hir_queries::lower_detached_java_expression(db, func, node);
        let DetachedArgument { types, thrown } =
            vlie_inference_bodies::detached_java_argument(db, func, &lowered, expected)
                .ok_or_else(unchecked)?;
        let error = compile_error(&types.diagnostics, node, text);
        let mut reader = Reader::new(db, primary, &lowered, &types, error);
        let mut kotlin = reader.read(node)?;
        kotlin.convert_to(as_primitive(db, expected));
        let thrown = thrown.ok_or_else(unchecked)?;
        // The call decides the type of a lambda or method reference.
        let ty = reader
            .ty(node)
            .filter(|_| !matches!(node.kind(), LAMBDA_EXPR | METHOD_REF_EXPR));
        let named = |part: &Part<'db>| match part {
            Part::Type(ty) => Some(*ty),
            Part::Text(_) => None,
        };
        Ok(Self {
            needs: Needs {
                tree: parse.cst(),
                view: primary.view,
                features: reader.features,
                members: reader.members,
                types: reader.parts.iter().filter_map(named).collect(),
                declared: reader.declared,
            },
            java: reader.parts,
            kotlin,
            thrown,
            ty,
        })
    }

    /// The checked exceptions that evaluating it throws, with their names.
    pub(super) fn thrown_names(
        &self,
        db: &'db dyn Db,
    ) -> impl Iterator<Item = (Type<'db>, SmolStr)> + '_ {
        self.thrown
            .iter()
            .map(move |&ty| (ty, exception_name(db, ty)))
    }

    /// The variables that it declares, as a lambda does with its parameters.
    pub(super) fn declared(&self) -> &[SmolStr] {
        &self.needs.declared
    }

    /// Checks that `taken` is no name that the expression declares.
    ///
    /// # Errors
    /// Returns [`Refusal::InvalidOption`] naming the one that is.
    pub(super) fn check_free(
        &self,
        db: &'db dyn Db,
        taken: impl Fn(&str) -> bool,
    ) -> Result<(), Refusal> {
        self.needs.check_free(&self.source(db), taken)
    }

    /// The text of the expression in `file`, whose types `writer` writes at
    /// the place of the call.
    ///
    /// # Errors
    /// Returns [`Refusal::UnrepresentableType`] when the place can't name a
    /// type, and [`Refusal::InvalidOption`] when its release lacks something
    /// of the expression, it can't access a member, a variable there has the
    /// name of one in the expression, or that has no Kotlin form.
    pub(super) fn render(
        &self,
        db: &'db dyn Db,
        file: SourceFile,
        at: rowan::TextSize,
        writer: &mut TypeWriter<'db>,
    ) -> Result<String, Refusal> {
        self.needs.check(db, file, at, &self.source(db))?;
        if file.language(db).is_kotlin() {
            return self.kotlin.render(db, writer).ok_or_else(|| {
                refused(format_smolstr!(
                    "default expression `{}` cannot be translated to Kotlin",
                    self.source(db)
                ))
            });
        }
        let mut text = String::new();
        for part in &self.java {
            match part {
                Part::Text(part) => text.push_str(part),
                Part::Type(ty) => text.push_str(&write_java(*ty, writer)?),
            }
        }
        Ok(text)
    }

    /// The expression as a message shows it.
    fn source(&self, db: &'db dyn Db) -> String {
        let part = |part: &Part<'db>| match part {
            Part::Text(text) => text.to_string(),
            Part::Type(ty) => match ty.kind(db) {
                TypeKind::Applied { base, .. } => base.fqn(db).class_path.join("."),
                _ => "_".to_owned(),
            },
        };
        self.java.iter().map(part).collect()
    }
}

fn write_java<'db>(ty: Type<'db>, writer: &mut TypeWriter<'db>) -> Result<String, Refusal> {
    match writer.write(ty, Slot::Other) {
        Ok(TypeSyntax::Java(node)) => Ok(node.syntax().text().to_string()),
        _ => Err(Refusal::UnrepresentableType),
    }
}

/// The first of `found` that is an error in the expression `node`, written
/// `text`.
fn compile_error(found: &[Diagnostic], node: &SyntaxNode, text: &str) -> Option<Refusal> {
    let first = found
        .iter()
        .filter(|found| found.kind.default_severity() == Severity::Error)
        .min_by_key(|found| found.range.start())?;
    Some(refused(match first.kind {
        DiagnosticKind::TypeMismatch if first.range == node.text_range() => format_smolstr!(
            "default value `{text}` is not assignable to the parameter type: {}",
            first.message()
        ),
        DiagnosticKind::LossyConversion => format_smolstr!(
            "default value `{text}` doesn't compile: {}; an argument isn't narrowed, so cast it",
            first.message()
        ),
        _ => format_smolstr!(
            "default expression `{text}` doesn't compile: {}",
            first.message()
        ),
    }))
}

/// The name of the exception class `ty` as a message shows it.
pub(super) fn exception_name(db: &dyn Db, ty: Type<'_>) -> SmolStr {
    class_of(db, ty)
        .and_then(|class| class.fqn(db).class_path.last().cloned())
        .unwrap_or_default()
}

/// Whether `ty` is a checked exception (JLS 11.1.1). Where the standard
/// library isn't available, a class counts as unchecked by the names of its
/// supertypes.
pub(super) fn is_checked_exception<'db>(
    db: &'db dyn Db,
    view: vlie_declaration_index::ClassViewKey<'db>,
    ty: Type<'db>,
) -> bool {
    let TypeKind::Applied { base, .. } = ty.kind(db) else {
        return false;
    };
    let above = crate::implementation::all_supertypes(db, view, *base);
    !std::iter::once(*base).chain(above).any(|class| {
        let fqn = class.fqn(db);
        fqn.class_path.len() == 1
            && matches!(fqn.package.as_str(), "java.lang" | "")
            && matches!(fqn.class_path[0].as_str(), "RuntimeException" | "Error")
    })
}
