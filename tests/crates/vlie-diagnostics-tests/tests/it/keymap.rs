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

/// javac names the same misfit of a lambda's result as `prob.found.req` with a
/// fragment of its own, which the descriptors for lambdas narrow the key by.
/// Any other fragment falls back to the codes that name the key alone.
#[test]
fn a_fragment_narrows_a_shared_javac_key() {
    let map = CompilerKeyMap::from_descriptors();
    let key = "compiler.err.prob.found.req";
    let codes = |fragment, kind| map.codes_narrowed(key, fragment, kind).unwrap();
    let lambda = codes(Some("compiler.misc.incompatible.ret.type.in.lambda"), None);
    assert!(lambda.iter().any(|c| c == "J08009"), "{lambda:?}");
    assert!(!lambda.iter().any(|c| c == "J08001"), "{lambda:?}");
    let bare = map.codes(key).unwrap();
    assert!(bare.iter().any(|c| c == "J08001"), "{bare:?}");
    assert!(!bare.iter().any(|c| c == "J08009"), "{bare:?}");
    for fragment in [
        None,
        Some("compiler.misc.inconvertible.types"),
        Some("incompatible.ret.type.in.lambdas"),
        Some(""),
    ] {
        assert_eq!(codes(fragment, None), bare, "{fragment:?}");
    }
    // The fragment reads the same without javac's prefix and as a warning, and
    // comes before the symbol kind.
    let short = "incompatible.ret.type.in.lambda";
    assert_eq!(codes(Some(short), Some("method")), lambda);
    assert_eq!(
        map.codes_narrowed("compiler.warn.prob.found.req", Some(short), None),
        Some(lambda)
    );
    // Only a javac key is narrowed.
    assert_eq!(
        map.codes_narrowed("prob.found.req", Some(short), None),
        None
    );
}

/// A kotlinc name carries nothing that narrows it.
#[test]
fn a_kotlinc_name_ignores_a_fragment_and_a_kind() {
    let map = CompilerKeyMap::from_descriptors();
    let name = "REDUNDANT_NULLABLE";
    let codes = map.codes(name);
    assert_eq!(codes, Some(&["K12012".to_string()][..]));
    assert_eq!(
        map.codes_narrowed(name, Some("method"), Some("method")),
        codes
    );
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
    for other in [
        "incubating.modules",
        "compiler.warn.incubating",
        "INCUBATING",
    ] {
        assert_eq!(CompilerKeyMap::outside_comparison(other), None, "{other}");
    }
    assert!(map.is_unmapped("compiler.err.no.such.key.in.any.descriptor"));
    assert_eq!(map.codes(key), None);
    // A key that only narrowed descriptors name is mapped.
    assert!(!map.is_unmapped("compiler.err.already.defined"));
}

#[test]
fn a_javac_key_is_found_under_either_prefix_and_keeps_every_code() {
    let map = CompilerKeyMap::from_descriptors();
    let codes = |key| map.codes(key).map(<[String]>::to_vec);
    let both = Some(vec!["J00001".to_owned(), "J00002".to_owned()]);
    assert_eq!(codes("compiler.err.illegal.char"), both);
    assert_eq!(codes("compiler.warn.illegal.char"), both);
    // A bare key reads as a kotlinc name, and a prefixed name as a javac key.
    assert_eq!(codes("illegal.char"), None);
    assert!(codes("SYNTAX").is_some_and(|codes| codes.len() > 1));
    assert_eq!(codes("compiler.err.SYNTAX"), None);
}

/// Several keys of one descriptor, narrowed ones included, lead to its code
/// once.
#[test]
fn a_key_names_each_code_once() {
    let map = CompilerKeyMap::from_descriptors();
    for kind in DiagnosticKind::ALL {
        let keys: Vec<String> = match kind.counterpart() {
            Counterpart::VlieOnly => continue,
            Counterpart::Javac(keys) => keys
                .iter()
                .map(|key| {
                    let bare = key.split(['(', '[']).next().unwrap();
                    format!("compiler.err.{bare}")
                })
                .collect(),
            Counterpart::Kotlinc(names) => names.iter().map(|&name| name.to_owned()).collect(),
        };
        for key in keys {
            // No fragment or kind of this name, so every narrowed code.
            let codes = map.codes_narrowed(&key, None, Some("none")).unwrap();
            let code = kind.code();
            assert!(codes.iter().filter(|&c| c == code).count() <= 1, "{key}");
        }
    }
}

#[test]
fn a_code_with_a_counterpart_is_not_vlie_only() {
    let map = CompilerKeyMap::from_descriptors();
    assert!(map.is_vlie_only("J50002"));
    for kind in DiagnosticKind::ALL {
        assert_eq!(
            map.is_vlie_only(kind.code()),
            kind.counterpart() == Counterpart::VlieOnly,
            "{}",
            kind.code()
        );
    }
    for code in ["J00001", "K00001", "J47001", "J99999", ""] {
        assert!(!map.is_vlie_only(code), "`{code}`");
    }
}
