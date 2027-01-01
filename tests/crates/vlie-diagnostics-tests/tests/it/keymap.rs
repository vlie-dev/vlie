// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_diagnostics::{CompilerKeyMap, Counterpart, DiagnosticKind};

#[test]
fn every_descriptor_with_a_compiler_counterpart_is_in_the_map() {
    let map = CompilerKeyMap::from_descriptors();
    for kind in DiagnosticKind::ALL {
        let code = kind.code();
        match kind.counterpart() {
            Counterpart::VlieOnly => assert!(map.is_vlie_only(code), "{code}"),
            Counterpart::Javac(keys) => {
                for key in keys {
                    let (bare, fragment, kind) = if let Some((bare, fragment)) = key.split_once('(')
                    {
                        (
                            bare,
                            Some(fragment.strip_suffix(')').expect("fragment suffix")),
                            None,
                        )
                    } else if let Some((bare, kind)) = key.split_once('[') {
                        (
                            bare,
                            None,
                            Some(kind.strip_suffix(']').expect("symbol suffix")),
                        )
                    } else {
                        (*key, None, None)
                    };
                    for prefix in ["compiler.err.", "compiler.warn."] {
                        let codes = map
                            .codes_narrowed(&format!("{prefix}{bare}"), fragment, kind)
                            .unwrap();
                        assert!(codes.iter().any(|c| c == code), "{key} -> {code}");
                    }
                }
            }
            Counterpart::Kotlinc(names) => {
                for name in names {
                    let codes = map.codes(name).unwrap();
                    assert!(codes.iter().any(|c| c == code), "{name} -> {code}");
                }
            }
        }
    }
}

/// ADR-0395 step 3: a descriptor key narrowed by a symbol kind maps only
/// the diagnostics whose first argument is of that kind, and a key only
/// narrowed descriptors name maps a diagnostic of another kind to all of
/// them.
#[test]
fn a_symbol_kind_narrows_a_shared_javac_key() {
    let map = CompilerKeyMap::from_descriptors();
    let key = "compiler.err.already.defined";
    let method = map.codes_narrowed(key, None, Some("method")).unwrap();
    assert!(method.iter().any(|c| c == "J05007"), "{method:?}");
    assert!(!method.iter().any(|c| c == "J05006"), "{method:?}");
    let component = map
        .codes_narrowed(key, None, Some("kindname.record.component"))
        .unwrap();
    assert_eq!(component, &["J05014".to_string()][..]);
    let other = map.codes_narrowed(key, None, Some("module")).unwrap();
    assert!(other.iter().any(|c| c == "J05007"), "{other:?}");
    assert!(other.iter().any(|c| c == "J05014"), "{other:?}");
}

#[test]
fn a_key_no_descriptor_names_is_unmapped() {
    let map = CompilerKeyMap::from_descriptors();
    assert_eq!(
        map.codes("compiler.err.no.such.key.in.any.descriptor"),
        None
    );
    assert_eq!(map.codes("NO_SUCH_KOTLINC_DIAGNOSTIC"), None);
}

/// A key about javac's own start is neither mapped nor unmapped, and no
/// descriptor names one.
#[test]
fn a_key_outside_the_comparison_is_not_unmapped() {
    let map = CompilerKeyMap::from_descriptors();
    let key = "compiler.warn.incubating.modules";
    assert!(CompilerKeyMap::outside_comparison(key).is_some());
    assert!(!map.is_unmapped(key));
    assert!(map.is_unmapped("compiler.err.no.such.key.in.any.descriptor"));
    assert_eq!(map.codes(key), None);
}

#[test]
fn a_javac_key_is_found_under_either_prefix_and_keeps_every_code() {
    let map = CompilerKeyMap::from_entries(
        &[("prob.found.req", &["J08001", "J20004"])],
        &[("TYPE_MISMATCH", &["K08001"])],
        &[],
    );
    assert_eq!(
        map.codes("compiler.err.prob.found.req"),
        Some(&["J08001".to_string(), "J20004".to_string()][..])
    );
    assert_eq!(
        map.codes("compiler.warn.prob.found.req")
            .map(<[String]>::len),
        Some(2)
    );
    assert_eq!(map.codes("prob.found.req"), None);
    assert_eq!(map.codes("TYPE_MISMATCH").map(<[String]>::len), Some(1));
}
