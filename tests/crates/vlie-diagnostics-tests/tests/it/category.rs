// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_diagnostics::{Category, ThemeKind};

#[test]
fn mm_roundtrips() {
    for category in Category::ALL {
        let mm = category.as_mm().unwrap();
        assert_eq!(Category::from_mm(mm).as_ref(), Some(category));
    }
    assert_eq!(Category::from_mm(39), None);
    assert_eq!(Category::from_mm(84), None);
    assert_eq!(Category::from_mm(100), None);
    for mm in 90..=99 {
        assert_eq!(Category::from_mm(mm), Some(Category::Internal));
    }
}

#[test]
fn themes_are_listed_in_mm_order() {
    let numbers: Vec<u8> = Category::ALL.iter().filter_map(Category::as_mm).collect();
    assert!(numbers.windows(2).all(|w| w[0] < w[1]), "{numbers:?}");
}

/// ADR-0399: themes below 40 mirror the compilers and the rest give advice.
#[test]
fn the_number_decides_the_kind() {
    for category in Category::ALL {
        let expected = if category.as_mm().unwrap() < 40 {
            ThemeKind::CompilerRule
        } else {
            ThemeKind::Advisory
        };
        assert_eq!(category.kind(), Some(expected), "{category:?}");
    }
}

#[test]
fn slug_roundtrips() {
    for category in Category::ALL {
        assert_eq!(
            Category::from_slug(category.slug().unwrap()).as_ref(),
            Some(category)
        );
    }
    assert_eq!(Category::from_slug("not-a-real-category"), None);
}

#[test]
fn dir_name_is_zero_padded() {
    assert_eq!(Category::Lexical.dir_name(), Some("00-lexical".to_string()));
    assert_eq!(
        Category::Nullness.dir_name(),
        Some("46-nullness".to_string())
    );
}

#[test]
fn internal_and_custom_have_no_mm_slug_or_kind() {
    let custom = Category::Custom("spring".into());
    for category in [Category::Internal, custom] {
        assert_eq!(category.as_mm(), None);
        assert_eq!(category.slug(), None);
        assert_eq!(category.kind(), None);
        assert!(category.languages().is_empty());
    }
}
