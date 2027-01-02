// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_test_support as _;

use vlie_core::closest_name;

#[test]
fn picks_the_fewest_edits_and_the_first_of_equals() {
    assert_eq!(closest_name("Stlye", ["security", "style"]), Some("style"));
    assert_eq!(closest_name("ac", ["ab", "ad"]), Some("ab"));
    assert_eq!(closest_name("a", <[&str; 0]>::default()), None);
}

/// Each edit is one character put in, taken out or replaced.
#[test]
fn each_kind_of_edit_counts_once() {
    for (name, near, far) in [
        // One character put in, against two replaced.
        ("colr", "color", "cozz"),
        // One taken out.
        ("colour", "color", "column"),
        // One replaced.
        ("bolor", "color", "cooler"),
        // A swap of two neighbors is two edits, as far as two replaced.
        ("ab", "axb", "ba"),
        // From `kitten` to `sitting` are three.
        ("kitten", "batten", "sitting"),
        // An empty name is as far away as a name is long.
        ("", "ab", "abc"),
    ] {
        assert_eq!(closest_name(name, [far, near]), Some(near), "{name:?}");
        assert_eq!(closest_name(name, [near, far]), Some(near), "{name:?}");
    }
}

/// A letter outside ASCII is one character and has a case.
#[test]
fn letters_outside_ascii_are_compared_as_characters() {
    assert_eq!(closest_name("\u{c4}B", ["xyb", "\u{e4}b"]), Some("\u{e4}b"));
    // One edit away, though two bytes differ.
    assert_eq!(closest_name("\u{e4}b", ["zzb", "ab"]), Some("ab"));
}

#[test]
fn a_known_name_is_its_own_suggestion() {
    let known = ["indent_width", "line_width", "indent_style"].map(String::from);
    for name in &known {
        assert_eq!(
            closest_name(&name.to_uppercase(), known.iter()),
            Some(name),
            "{name}"
        );
    }
}
