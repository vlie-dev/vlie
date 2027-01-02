// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeSet;

use vlie_core::Language;
use vlie_diagnostics::Category;

use crate::mm;

/// The gold tests and the reference name a theme's directory `MM-slug`.
#[test]
fn a_directory_name_is_the_two_digit_number_and_the_slug() {
    assert_eq!(Category::Lexical.dir_name(), Some("00-lexical".to_string()));
    assert_eq!(
        Category::Nullness.dir_name(),
        Some("46-nullness".to_string())
    );
    for category in Category::ALL {
        let name = category.dir_name().unwrap();
        let (number, slug) = name.split_once('-').unwrap();
        assert_eq!(number.len(), 2, "{name}");
        assert_eq!(Some(slug), category.slug(), "{name}");
    }
}

/// Themes below 40 mirror the compilers, 40 to 83 give advice, and 34 to 39
/// and the internal band from 84 on hold no theme.
#[test]
fn themes_are_listed_in_number_order_with_none_in_the_gaps() {
    let numbers: Vec<u8> = Category::ALL.iter().filter_map(mm).collect();
    assert_eq!(numbers.len(), Category::ALL.len());
    assert!(numbers.windows(2).all(|w| w[0] < w[1]), "{numbers:?}");
    for unused in [34, 39, 55, 59, 65, 75, 84, 90, 99] {
        assert!(!numbers.contains(&unused), "{unused}");
    }
    assert_eq!(numbers.last(), Some(&83));
}

#[test]
fn a_slug_names_its_theme_alone() {
    for category in Category::ALL {
        let slug = category.slug().unwrap();
        assert_eq!(Category::from_slug(slug).as_ref(), Some(category));
        assert!(
            slug.bytes().all(|b| b.is_ascii_lowercase() || b == b'-'),
            "{slug}"
        );
    }
    let slugs: BTreeSet<_> = Category::ALL.iter().filter_map(Category::slug).collect();
    assert_eq!(slugs.len(), Category::ALL.len());
    for other in [
        "",
        "not-a-real-category",
        "Nullness",
        "46-nullness",
        "46",
        "internal",
        "spring",
    ] {
        assert_eq!(Category::from_slug(other), None, "{other}");
    }
}

#[test]
fn a_theme_lists_its_languages_once_with_java_first() {
    for category in Category::ALL {
        assert!(
            matches!(
                category.languages(),
                [Language::Java, Language::Kotlin] | [Language::Java] | [Language::Kotlin]
            ),
            "{category:?}"
        );
    }
    assert_eq!(Category::Modules.languages(), [Language::Java]);
    assert_eq!(Category::SmartCasts.languages(), [Language::Kotlin]);
}

/// Neither is a theme, so no configuration can name either.
#[test]
fn internal_and_custom_have_no_number_slug_or_language() {
    let custom = Category::Custom("spring".into());
    for category in [Category::Internal, custom] {
        assert_eq!(category.dir_name(), None);
        assert_eq!(category.slug(), None);
        assert!(category.languages().is_empty());
        assert!(!Category::ALL.contains(&category));
    }
}
