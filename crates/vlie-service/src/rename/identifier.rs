// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::borrow::Cow;

use vlie_common::{JavaVersion, Language};
use vlie_hir::DefKind;
use vlie_parser::ast::java::make::{Identifier, NameContext};
use vlie_salsa::{Db, SourceFile};

/// `name` in the backticks Kotlin needs around a name that isn't an
/// identifier by itself, such as a keyword or a test's sentence. `None` when
/// it needs none, or holds a character that backticks don't allow either.
pub(crate) fn kotlin_quoted(name: &str) -> Option<String> {
    let quotable = !name.is_empty()
        && !name.chars().any(|c| {
            c.is_control()
                || matches!(
                    c,
                    '`' | '.' | ';' | ':' | '\\' | '/' | '[' | ']' | '<' | '>'
                )
        });
    (quotable && !is_plain_identifier(name, Language::Kotlin)).then(|| format!("`{name}`"))
}

/// `name` as Kotlin source writes it, in backticks where it needs them.
pub(crate) fn kotlin_name(name: &str) -> Cow<'_, str> {
    kotlin_quoted(name).map_or(Cow::Borrowed(name), Cow::Owned)
}

/// The dotted `path` as Kotlin source writes it, each name in backticks where
/// it needs them. The `*` that ends an import isn't a name.
pub(crate) fn kotlin_path(path: &str) -> Cow<'_, str> {
    let spelled = |name| match name {
        "*" => Cow::Borrowed(name),
        _ => kotlin_name(name),
    };
    if path
        .split('.')
        .all(|name| matches!(spelled(name), Cow::Borrowed(_)))
    {
        return Cow::Borrowed(path);
    }
    Cow::Owned(path.split('.').map(spelled).collect::<Vec<_>>().join("."))
}

/// Whether a declaration of `language` can take the name `name`: an
/// identifier of the language, or in Kotlin any name backticks can write.
pub fn is_identifier(name: &str, language: Language) -> bool {
    is_plain_identifier(name, language)
        || language != Language::Java && kotlin_quoted(name).is_some()
}

/// Whether `name` is an identifier `language` accepts as it stands.
pub(crate) fn is_plain_identifier(name: &str, language: Language) -> bool {
    if language.is_kotlin() {
        return vlie_parser::ast::kotlin::make::is_plain_name(name);
    }
    // The latest release has the most reserved words, so a name it accepts is
    // an identifier in every file.
    Identifier::new(name, JavaVersion::LATEST, NameContext::Ordinary).is_ok()
}

/// Whether the release of the Java file `source` takes the identifier `name`
/// in `slot` (JLS 3.9).
pub(crate) fn fits_java_slot(
    db: &dyn Db,
    source: SourceFile,
    slot: NameContext,
    name: &str,
) -> bool {
    let release = vlie_salsa::resolve_target_versions(db, source.file_id(db)).java;
    Identifier::new(name, release, slot).is_ok()
}

/// Whether the Java file `source` can't name the type `symbol` by the
/// identifier `name`, because its release restricts that name.
pub(super) fn is_restricted_type_name(
    db: &dyn Db,
    source: SourceFile,
    symbol: &DefKind<'_>,
    name: &str,
) -> bool {
    matches!(symbol, DefKind::Type(_))
        && source.language(db) == Language::Java
        && !fits_java_slot(db, source, NameContext::Type, name)
}
