// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

mod cases {
    use vlie_extension_wasm::execution_error_reason;

    #[test]
    fn handle_limit_error_surfaces_reason() {
        let err =
            wasmtime::Error::msg("cannot allocate another handle: store handle limit exceeded");
        assert_eq!(
            execution_error_reason(None, &err, "p", "members"),
            "cannot allocate another handle: store handle limit exceeded"
        );
        let other = wasmtime::Error::msg("internal detail");
        assert_eq!(
            execution_error_reason(None, &other, "p", "members"),
            "component execution failed"
        );
    }
}
