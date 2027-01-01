// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Checked package names for file operations and starting text.

use rowan::TextRange;
use smol_str::SmolStr;
use vlie_core::{JavaVersion, Language};
use vlie_parse_queries::SyntaxNode;
use vlie_parse_queries::ast::java::make::{Identifier, NameContext};
use vlie_salsa::{Db, SourceFile};
use vlie_syntax_kind::SyntaxKind;

use crate::formatting::line_ending;

/// A package's semantic name and its checked source spelling.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PackageName {
    raw: SmolStr,
    spelling: String,
    language: Language,
    release: JavaVersion,
}

impl PackageName {
    /// Check a dot-separated semantic package name, empty for the default
    /// package, against the compilation's language rules.
    pub fn parse(raw: &str, language: Language, release: JavaVersion) -> Option<Self> {
        if raw.is_empty() {
            return Self::from_segments(&[], language, release);
        }
        Self::from_segments(&raw.split('.').collect::<Vec<_>>(), language, release)
    }

    /// Check physical directory segments without interpreting embedded dots
    /// as package separators. Kotlin segments may require backticks.
    pub fn from_segments(
        segments: &[&str],
        language: Language,
        release: JavaVersion,
    ) -> Option<Self> {
        let mut spelling = Vec::with_capacity(segments.len());
        for &segment in segments {
            if segment.is_empty() || segment.contains('.') {
                return None;
            }
            if language == Language::Java {
                Identifier::new(
                    segment,
                    release.max(JavaVersion::MIN),
                    NameContext::Ordinary,
                )
                .ok()?;
                spelling.push(segment.to_owned());
            } else if language.is_kotlin() && crate::rename::is_identifier(segment, language) {
                spelling.push(crate::rename::kotlin_name(segment).into_owned());
            } else {
                return None;
            }
        }
        Some(Self {
            raw: segments.join(".").into(),
            spelling: spelling.join("."),
            language,
            release: release.max(JavaVersion::MIN),
        })
    }

    /// Validate a package explicitly requested for a file in its current
    /// compilation views, as when a script changes a package in place.
    pub fn for_source(db: &dyn Db, source: SourceFile, raw: &str) -> Option<Self> {
        let views = vlie_salsa::physical_views(db, source.file_id(db));
        let mut packages = views.iter().map(|&id| {
            let file = db.lookup_file(id)?;
            Self::parse(
                raw,
                file.language(db),
                vlie_salsa::resolve_target_versions(db, id).java,
            )
        });
        let mut package = packages.next()??;
        for other in packages {
            if !package.merge(&other?) {
                return None;
            }
        }
        Some(package)
    }

    /// Combine the same package checked for two compilation views, retaining
    /// the strictest Java level. A disagreement leaves this package intact.
    pub fn merge(&mut self, other: &Self) -> bool {
        if self.raw != other.raw
            || self.spelling != other.spelling
            || self.language != other.language
        {
            return false;
        }
        self.release = self.release.max(other.release);
        true
    }

    /// The highest Java source level this package was checked against.
    pub fn release(&self) -> JavaVersion {
        self.release
    }

    /// The language whose grammar admits this spelling.
    pub(super) fn language(&self) -> Language {
        self.language
    }

    /// The unescaped semantic name used by declaration and package indexes.
    pub fn raw(&self) -> &str {
        &self.raw
    }

    /// The checked spelling used in a package directive.
    pub fn spelling(&self) -> &str {
        &self.spelling
    }
}

/// Whether a file stem can name a Java class at the compilation's release.
pub fn java_class_name(stem: &str, release: JavaVersion) -> bool {
    Identifier::new(stem, release.max(JavaVersion::MIN), NameContext::Type).is_ok()
}

/// The edit that makes `file` declare `package`: the name of its package
/// declaration replaced, keeping the annotations before its keyword; one
/// inserted after the file's header; or the declaration removed for the
/// default package.
pub(super) fn package_edit(
    db: &dyn Db,
    file: SourceFile,
    package: &PackageName,
) -> Option<(TextRange, String)> {
    let package = package.spelling().to_owned();
    let parse = vlie_parse_queries::queries::full_cst(db, file);
    let root = SyntaxNode::new_root(parse.green().clone());
    let terminator = if file.language(db) == Language::Java {
        ";"
    } else {
        ""
    };
    let declaration = root.descendants().find(|n| {
        matches!(
            n.kind(),
            SyntaxKind::PACKAGE_DECL | SyntaxKind::KT_PACKAGE_DIRECTIVE
        )
    });
    let Some(declaration) = declaration else {
        if package.is_empty() {
            return None;
        }
        let content = file.content(db);
        let declared = format!("package {package}{terminator}");
        let blank = line_ending(content).repeat(2);
        return Some(match crate::imports::header_end(&root, content) {
            Some(end) => (TextRange::empty(end), format!("{blank}{declared}")),
            None => (TextRange::empty(0.into()), format!("{declared}{blank}")),
        });
    };
    if package.is_empty() {
        return Some((declaration.text_range(), String::new()));
    }
    // The name is what follows the keyword, which annotations can precede.
    let names: Vec<_> = declaration
        .descendants_with_tokens()
        .filter_map(|e| e.into_token())
        .filter(|t| !t.kind().is_trivia())
        .skip_while(|t| !matches!(t.kind(), SyntaxKind::PACKAGE_KW | SyntaxKind::KT_PACKAGE_KW))
        .skip(1)
        .filter(|t| t.kind() != SyntaxKind::SEMICOLON)
        .collect();
    let (first, last) = (names.first()?, names.last()?);
    Some((
        TextRange::new(first.text_range().start(), last.text_range().end()),
        package,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn package_names_follow_language_and_release() {
        let java = Language::Java;
        let kotlin = Language::Kotlin;
        let old = JavaVersion::MIN;
        let current = JavaVersion::LATEST;
        assert!(PackageName::parse("_", java, old).is_some());
        assert!(PackageName::parse("_", java, current).is_none());
        assert!(PackageName::parse("class", java, old).is_none());
        assert!(PackageName::parse("record.var.$money", java, current).is_some());
        assert!(java_class_name("record", old));
        assert!(!java_class_name("record", current));
        let name = PackageName::from_segments(&["when", "with space"], kotlin, current).unwrap();
        assert_eq!(name.raw(), "when.with space");
        assert_eq!(name.spelling(), "`when`.`with space`");
        assert!(PackageName::from_segments(&["a.b"], kotlin, current).is_none());
        assert!(PackageName::from_segments(&["a`b"], kotlin, current).is_none());
    }
}
