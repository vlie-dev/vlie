// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::cell::Cell;

use semantic::Host;
use vlie_extension_abi::{CallError, PluginFailure};
use vlie_extension_wasm::WasmHost;
use vlie_extension_wasm::imports::{CallState, semantic, types};

const HOSTCALL_BYTES: usize = 1024 * 1024;

fn host() -> WasmHost {
    let mut host = WasmHost::default();
    crate::host::load(&mut host, "pack", "(component)").unwrap();
    host
}

fn empty_arena() -> types::Arena {
    types::Arena {
        types: Vec::new(),
        values: Vec::new(),
        members: Vec::new(),
    }
}

#[test]
fn every_semantic_import_polls_cancellation_and_returns_none() {
    type Import = fn(&mut CallState) -> wasmtime::Result<bool>;
    let calls: [(&str, Import); 6] = [
        ("resolve", |state| {
            state.resolve(0).map(|answer| answer.is_none())
        }),
        ("resolve-path", |state| {
            state
                .resolve_path("p.C".into())
                .map(|answer| answer.is_none())
        }),
        ("type-of", |state| {
            state.type_of(0).map(|answer| answer.is_none())
        }),
        ("annotations", |state| {
            state.annotations(0).map(|answer| answer.is_none())
        }),
        ("supertypes", |state| {
            state
                .supertypes(empty_arena(), 0)
                .map(|answer| answer.is_none())
        }),
        ("dependencies", |state| {
            state.dependencies().map(|answer| answer.is_none())
        }),
    ];
    let host = host();
    for (name, call) in calls {
        let probes = Cell::new(0);
        let probe = || {
            probes.set(probes.get() + 1);
            false
        };
        let normal = host.run("pack", name, &probe, |store, _| call(store.data_mut()));
        assert_eq!(normal.result, Ok(true), "{name}");
        assert_eq!(probes.get(), 3, "{name}");

        probes.set(0);
        let cancelled = || {
            probes.set(probes.get() + 1);
            probes.get() == 2
        };
        let run = host.run("pack", name, &cancelled, |store, _| {
            // Deliberately handle the error in the guest boundary: the state
            // must still record cancellation even if the final probe is false.
            assert!(call(store.data_mut()).is_err(), "{name}");
            Ok(())
        });
        assert_eq!(run.result, Err(CallError::Cancelled), "{name}");
        assert_eq!(probes.get(), 2, "{name}");
    }
}

#[test]
fn semantic_import_path_budget_charges_utf16_upper_bound() {
    let host = host();
    let run = host.run("pack", "resolve-path", &|| false, |store, _| {
        let state = store.data_mut();
        // Each UTF-8 byte charges two bytes irrespective of scalar count.
        for path in [
            "x".repeat(HOSTCALL_BYTES / 2),
            "é".repeat(HOSTCALL_BYTES / 4),
        ] {
            for _ in 0..8 {
                assert!(state.resolve_path(path.clone())?.is_none());
            }
        }
        // No input bytes are left; zero-size and scalar queries remain valid.
        assert!(state.resolve_path(String::new())?.is_none());
        assert!(state.resolve(u32::MAX)?.is_none());
        assert!(state.type_of(u32::MAX)?.is_none());
        assert!(state.annotations(u32::MAX)?.is_none());
        assert!(state.dependencies()?.is_none());
        assert!(state.supertypes(empty_arena(), u32::MAX)?.is_none());
        state.resolve_path("x".to_owned()).map(|_| ())
    });
    assert_eq!(
        run.result,
        Err(PluginFailure::Error(
            "pack pack, rule resolve-path: host import input budget exceeded 16777216 bytes"
                .to_owned()
        )
        .into())
    );
    // A new call gets an independent budget.
    let next = host.run("pack", "resolve-path", &|| false, |store, _| {
        store
            .data_mut()
            .resolve_path("x".to_owned())
            .map(|answer| answer.is_none())
    });
    assert_eq!(next.result, Ok(true));
}

#[test]
fn semantic_import_arena_budget_charges_for_each_nonempty_collection() {
    let host = host();
    let factories: [fn() -> types::Arena; 3] = [
        || types::Arena {
            types: vec![types::Type::Other],
            ..empty_arena()
        },
        || types::Arena {
            values: vec![types::AnnotationValue::Other],
            ..empty_arena()
        },
        || types::Arena {
            members: vec![types::Member::EnumConstant(types::EnumConstantOut {
                name: "E".to_owned(),
                cause: None,
            })],
            ..empty_arena()
        },
    ];
    for factory in factories {
        let run = host.run("pack", "supertypes", &|| false, |store, _| {
            let state = store.data_mut();
            for _ in 0..16 {
                assert!(state.supertypes(factory(), 0)?.is_none());
            }
            // An empty arena consumes no lifting allowance.
            assert!(state.supertypes(empty_arena(), 0)?.is_none());
            state.supertypes(factory(), 0).map(|_| ())
        });
        assert_eq!(
            run.result,
            Err(PluginFailure::Error(
                "pack pack, rule supertypes: host import input budget exceeded 16777216 bytes"
                    .to_owned()
            )
            .into())
        );
    }
}

#[test]
fn semantic_import_cancellation_precedes_exhausted_budget() {
    let host = host();
    let probes = Cell::new(0);
    let probe = || {
        probes.set(probes.get() + 1);
        probes.get() == 18
    };
    let run = host.run("pack", "supertypes", &probe, |store, _| {
        let state = store.data_mut();
        let arena = || types::Arena {
            types: vec![types::Type::Other],
            ..empty_arena()
        };
        for _ in 0..16 {
            assert!(state.supertypes(arena(), 0)?.is_none());
        }
        state.supertypes(arena(), 0).map(|_| ())
    });
    assert_eq!(run.result, Err(CallError::Cancelled));
    assert_eq!(probes.get(), 18);
}
