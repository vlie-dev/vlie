// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Contract check that every entry in `vlie_analysis_symbols::kotlin_stdlib`
//! resolves against the pinned Kotlin standard library archive (`SPC-0250`).

use rustc_hash::FxHashSet;
use smol_str::SmolStr;
use vlie_analysis_symbols::kotlin_stdlib::{StdlibCallee, entries};
use vlie_binary_archives::{JarClassIndex, JarReader};
use vlie_binary_declarations::KotlinMemberInfo;

/// Every callee the standard library jar declares, from its facade classes,
/// built-in classes, and class files.
fn stdlib_callees(jar: &std::path::Path) -> FxHashSet<StdlibCallee> {
    let index = JarClassIndex::build_from_path(jar, None).expect("the jar is readable");
    let mut reader = JarReader::from_path(jar).expect("the jar opens");
    let mut stubs = Vec::new();
    for (fqn, entry) in index.iter() {
        if let Some(stub) = index.builtin_stub(fqn) {
            stubs.push(stub.clone());
        } else if let Ok(stub) = reader.read_class(entry.path()) {
            stubs.push(stub);
        }
    }
    let mut out = FxHashSet::default();
    for stub in &stubs {
        let Some(info) = stub.kotlin_info.as_ref() else {
            continue;
        };
        let class = stub.fqn.replace('$', ".");
        let package = class.rsplit_once('.').map_or("", |(package, _)| package);
        let container = if info.is_file_facade { package } else { &class };
        for member in &stub.members {
            match member.kotlin_info.as_ref() {
                Some(KotlinMemberInfo::Function(f)) => {
                    out.insert(StdlibCallee::of_function(container, f));
                }
                Some(KotlinMemberInfo::Property(p)) => {
                    out.insert(StdlibCallee::of_property(container, p));
                }
                Some(KotlinMemberInfo::Constructor(c)) => {
                    out.insert(StdlibCallee::of_constructor(&class, c));
                }
                _ => {}
            }
        }
    }
    out
}

#[test]
fn every_entry_resolves_against_the_stdlib() {
    let jar = vlie_binary_archives::detect_kotlin_stdlib();
    if vlie_test_support::lacks("the Kotlin standard library jar", jar.is_some()) {
        return;
    }
    let declared = stdlib_callees(&jar.expect("checked above"));
    let missing: Vec<&str> = entries()
        .iter()
        .filter(|entry| {
            let key = StdlibCallee {
                kind: entry.kind,
                name: SmolStr::new(entry.name),
                receiver: entry.receiver.map(SmolStr::new),
                params: entry.params.iter().map(|p| SmolStr::new(*p)).collect(),
            };
            !declared.contains(&key)
        })
        .map(|entry| entry.id)
        .collect();
    assert!(
        missing.is_empty(),
        "entries absent from the Kotlin standard library: {missing:?}"
    );
}
