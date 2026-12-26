// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Source language bounds for registered code actions.

use vlie_common::{JavaVersion, KotlinVersion, Language};
use vlie_salsa::{Db, SourceFile};

use super::FixProvider;

/// A source language version required or accepted by a code action.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum LanguageLevel {
    /// Java source release.
    Java(JavaVersion),
    /// Kotlin language version, including scripts.
    Kotlin(KotlinVersion),
}

impl LanguageLevel {
    pub(super) fn of_file(db: &dyn Db, file: SourceFile) -> Option<Self> {
        let versions = vlie_salsa::resolve_target_versions(db, file.file_id(db));
        match file.language(db) {
            Language::Java => Some(Self::Java(versions.java)),
            Language::Kotlin | Language::KotlinScript => Some(Self::Kotlin(versions.kotlin)),
            _ => None,
        }
    }

    fn at_least(self, minimum: Self) -> bool {
        match (self, minimum) {
            (Self::Java(a), Self::Java(b)) => a >= b,
            (Self::Kotlin(a), Self::Kotlin(b)) => a >= b,
            _ => false,
        }
    }
}

pub(super) fn supports(
    provider: &dyn FixProvider,
    language: Language,
    level: Option<LanguageLevel>,
) -> bool {
    provider.languages().contains(&language)
        && provider
            .min_level()
            .is_none_or(|minimum| level.is_some_and(|level| level.at_least(minimum)))
        && provider
            .max_level()
            .is_none_or(|maximum| level.is_some_and(|level| maximum.at_least(level)))
}
