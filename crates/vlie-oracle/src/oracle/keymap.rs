// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The map from compiler diagnostics to Vlie codes, built at run time from the
//! descriptors' compiler counterparts (ADR-0383, ADR-0395).
//!
//! Building it from the descriptor table means the map can't drift from the
//! codes it maps: a code gains a pairing when its descriptor names a compiler
//! key, and a key no descriptor names is reported as unmapped.

use std::collections::{BTreeMap, BTreeSet};

use vlie_common::{Counterpart, DiagnosticKind};

/// The prefixes javac puts before a key the descriptors name bare.
const JAVAC_PREFIXES: [&str; 2] = ["compiler.err.", "compiler.warn."];

/// Compiler keys to the Vlie codes whose descriptors name them, and the codes
/// with no compiler counterpart (REQ-9724, REQ-9745).
///
/// One key may map to several codes, because Vlie's codes are finer than the
/// compilers' keys. A descriptor narrows a javac key by its first
/// `compiler.misc` fragment by writing it in parentheses,
/// `prob.found.req(incompatible.ret.type.in.lambda)`, or by the symbol kind
/// javac prints as its first argument by writing the kind without its
/// `kindname.` prefix in brackets, `already.defined[method]`. A javac
/// diagnostic with that fragment, or else that kind, maps to those codes,
/// and any other to the codes named without either.
#[derive(Debug, Default)]
pub(crate) struct KeyMap {
    /// Bare javac keys, such as `prob.found.req`.
    javac: BTreeMap<String, Vec<String>>,
    /// Bare javac keys with the bare fragment that narrows them.
    javac_fragment: BTreeMap<(String, String), Vec<String>>,
    /// Bare javac keys with the symbol kind that narrows them, such as
    /// `record.component`.
    javac_kind: BTreeMap<(String, String), Vec<String>>,
    /// Bare javac keys with every code a narrowed descriptor names for them.
    javac_narrowed: BTreeMap<String, Vec<String>>,
    /// kotlinc diagnostic names, such as `INITIALIZER_TYPE_MISMATCH`.
    kotlinc: BTreeMap<String, Vec<String>>,
    /// Codes whose descriptor declares no compiler counterpart.
    vlie_only: BTreeSet<String>,
}

impl KeyMap {
    /// Builds the map from every descriptor in the table.
    pub(crate) fn from_descriptors() -> Self {
        Self::from_kinds(DiagnosticKind::ALL)
    }

    fn from_kinds(kinds: &[DiagnosticKind]) -> Self {
        let mut map = KeyMap::default();
        for kind in kinds {
            let code = kind.code().to_string();
            match kind.counterpart() {
                Counterpart::VlieOnly => {
                    map.vlie_only.insert(code);
                }
                Counterpart::Javac(keys) => {
                    for key in keys {
                        let narrowed = match split_narrowing(key) {
                            Some(Narrowing::Fragment(bare, fragment)) => {
                                Some((&mut map.javac_fragment, bare, fragment))
                            }
                            Some(Narrowing::Kind(bare, kind)) => {
                                Some((&mut map.javac_kind, bare, kind))
                            }
                            None => None,
                        };
                        match narrowed {
                            Some((table, bare, by)) => {
                                let codes =
                                    table.entry((bare.to_string(), by.to_string())).or_default();
                                if !codes.contains(&code) {
                                    codes.push(code.clone());
                                }
                                push_code(&mut map.javac_narrowed, bare, &code);
                            }
                            None => push_code(&mut map.javac, key, &code),
                        }
                    }
                }
                Counterpart::Kotlinc(names) => {
                    for name in names {
                        push_code(&mut map.kotlinc, name, &code);
                    }
                }
            }
        }
        map
    }

    /// The Vlie codes the compiler diagnostic `d` maps to, narrowed by its
    /// fragment and its symbol kind ([`Self::codes_narrowed`]).
    pub(crate) fn codes_of(&self, d: &super::parse::ToolDiagnostic) -> Option<&[String]> {
        self.codes_narrowed(&d.key, d.fragment.as_deref(), d.kind.as_deref())
    }

    /// The Vlie codes a compiler diagnostic maps to, narrowed by its
    /// `compiler.misc` fragment where a descriptor names that fragment, and
    /// else by its symbol kind, `kindname.` dropped, where one names that.
    pub(crate) fn codes_narrowed(
        &self,
        compiler_key: &str,
        fragment: Option<&str>,
        kind: Option<&str>,
    ) -> Option<&[String]> {
        if let Some(bare) = javac_bare_key(compiler_key) {
            if let Some(fragment) = fragment {
                let fragment = fragment.strip_prefix("compiler.misc.").unwrap_or(fragment);
                if let Some(codes) = self
                    .javac_fragment
                    .get(&(bare.to_string(), fragment.to_string()))
                {
                    return Some(codes);
                }
            }
            if let Some(kind) = kind {
                let kind = kind.strip_prefix("kindname.").unwrap_or(kind);
                if let Some(codes) = self.javac_kind.get(&(bare.to_string(), kind.to_string())) {
                    return Some(codes);
                }
            }
        }
        self.codes(compiler_key).or_else(|| {
            // A key only narrowed descriptors name maps to all of them when
            // the diagnostic's own fragment and kind name none.
            let bare = javac_bare_key(compiler_key)?;
            self.javac_narrowed.get(bare).map(Vec::as_slice)
        })
    }

    /// The Vlie codes a compiler key maps to, or `None` when no descriptor
    /// names it. A key with a javac prefix is looked up among javac's keys,
    /// any other key among kotlinc's names.
    pub(crate) fn codes(&self, compiler_key: &str) -> Option<&[String]> {
        let codes = match javac_bare_key(compiler_key) {
            Some(bare) => self.javac.get(bare),
            None => self.kotlinc.get(compiler_key),
        };
        codes.map(Vec::as_slice)
    }

    /// Whether `code`'s descriptor declares no compiler counterpart.
    pub(crate) fn is_vlie_only(&self, code: &str) -> bool {
        self.vlie_only.contains(code)
    }

    /// A map holding exactly the given entries, for tests of the report.
    #[cfg(test)]
    pub(crate) fn from_entries(
        javac: &[(&str, &[&str])],
        kotlinc: &[(&str, &[&str])],
        vlie_only: &[&str],
    ) -> Self {
        let mut map = KeyMap::default();
        for (key, codes) in javac {
            for code in *codes {
                push_code(&mut map.javac, key, code);
            }
        }
        for (name, codes) in kotlinc {
            for code in *codes {
                push_code(&mut map.kotlinc, name, code);
            }
        }
        map.vlie_only = vlie_only.iter().map(|code| code.to_string()).collect();
        map
    }
}

fn push_code(map: &mut BTreeMap<String, Vec<String>>, key: &str, code: &str) {
    let codes = map.entry(key.to_string()).or_default();
    if !codes.iter().any(|c| c == code) {
        codes.push(code.to_string());
    }
}

/// How a descriptor key narrows the javac key it names.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum Narrowing<'a> {
    /// `key(fragment)`: by the diagnostic's first `compiler.misc` fragment.
    Fragment(&'a str, &'a str),
    /// `key[kind]`: by the symbol kind of its first argument.
    Kind(&'a str, &'a str),
}

/// A descriptor key written `key(fragment)` or `key[kind]`, split into its
/// parts, or `None` for a bare key.
fn split_narrowing(key: &str) -> Option<Narrowing<'_>> {
    if let Some((bare, rest)) = key.split_once('(') {
        return Some(Narrowing::Fragment(bare, rest.strip_suffix(')')?));
    }
    let (bare, rest) = key.split_once('[')?;
    Some(Narrowing::Kind(bare, rest.strip_suffix(']')?))
}

/// The key without its `compiler.err.` or `compiler.warn.` prefix, or `None`
/// when it has neither and so isn't a javac key.
fn javac_bare_key(key: &str) -> Option<&str> {
    JAVAC_PREFIXES
        .iter()
        .find_map(|prefix| key.strip_prefix(prefix))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_descriptor_with_a_compiler_counterpart_is_in_the_map() {
        let map = KeyMap::from_descriptors();
        for kind in DiagnosticKind::ALL {
            let code = kind.code();
            match kind.counterpart() {
                Counterpart::VlieOnly => assert!(map.is_vlie_only(code), "{code}"),
                Counterpart::Javac(keys) => {
                    for key in keys {
                        let (bare, fragment, kind) = match split_narrowing(key) {
                            Some(Narrowing::Fragment(bare, fragment)) => {
                                (bare, Some(fragment), None)
                            }
                            Some(Narrowing::Kind(bare, kind)) => (bare, None, Some(kind)),
                            None => (*key, None, None),
                        };
                        for prefix in JAVAC_PREFIXES {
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

    /// ADR-0395 step 3: a fragment-narrowed descriptor key maps only the
    /// diagnostics with that fragment, and the rest fall back to the codes
    /// named without one.
    #[test]
    fn a_fragment_narrows_a_shared_javac_key() {
        let mut map = KeyMap::from_entries(&[("prob.found.req", &["J08001"])], &[], &[]);
        map.javac_fragment.insert(
            (
                "prob.found.req".to_string(),
                "incompatible.ret.type.in.lambda".to_string(),
            ),
            vec!["J08009".to_string()],
        );
        let key = "compiler.err.prob.found.req";
        assert_eq!(
            map.codes_narrowed(
                key,
                Some("compiler.misc.incompatible.ret.type.in.lambda"),
                None
            ),
            Some(&["J08009".to_string()][..])
        );
        assert_eq!(
            map.codes_narrowed(key, Some("compiler.misc.inconvertible.types"), None),
            Some(&["J08001".to_string()][..])
        );
        assert_eq!(
            split_narrowing("a.b(c.d)"),
            Some(Narrowing::Fragment("a.b", "c.d"))
        );
    }

    /// ADR-0395 step 3: a descriptor key narrowed by a symbol kind maps only
    /// the diagnostics whose first argument is of that kind, and a key only
    /// narrowed descriptors name maps a diagnostic of another kind to all of
    /// them.
    #[test]
    fn a_symbol_kind_narrows_a_shared_javac_key() {
        assert_eq!(
            split_narrowing("already.defined[record.component]"),
            Some(Narrowing::Kind("already.defined", "record.component"))
        );
        let map = KeyMap::from_descriptors();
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
        let map = KeyMap::from_descriptors();
        assert_eq!(
            map.codes("compiler.err.no.such.key.in.any.descriptor"),
            None
        );
        assert_eq!(map.codes("NO_SUCH_KOTLINC_DIAGNOSTIC"), None);
    }

    #[test]
    fn a_javac_key_is_found_under_either_prefix_and_keeps_every_code() {
        let map = KeyMap::from_entries(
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
}
