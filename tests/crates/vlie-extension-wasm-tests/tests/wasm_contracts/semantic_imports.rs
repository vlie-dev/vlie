// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

mod cases {
    use std::cell::Cell;

    use semantic::Host;
    use vlie_extension_wasm::imports::{CallState, semantic, types, with_cancellation};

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
                    .supertypes(
                        types::Arena {
                            types: Vec::new(),
                            values: Vec::new(),
                            members: Vec::new(),
                        },
                        0,
                    )
                    .map(|answer| answer.is_none())
            }),
            ("dependencies", |state| {
                state.dependencies().map(|answer| answer.is_none())
            }),
        ];
        for (name, call) in calls {
            let probes = Cell::new(0);
            let mut state = CallState::default();
            let probe = || {
                probes.set(probes.get() + 1);
                false
            };
            assert!(
                with_cancellation(&probe, || call(&mut state)).unwrap(),
                "{name}"
            );
            assert_eq!(probes.get(), 1, "{name}");
            let cancelled = || {
                probes.set(probes.get() + 1);
                true
            };
            assert!(
                with_cancellation(&cancelled, || call(&mut state)).is_err(),
                "{name}"
            );
            assert!(state.was_cancelled(), "{name}");
            assert_eq!(probes.get(), 2, "{name}");
        }
    }
}
