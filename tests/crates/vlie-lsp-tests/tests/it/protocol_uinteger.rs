// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use gen_lsp_types::{CodeActionParams, ExecuteCommandParams, FormattingOptions};
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use serde::Serialize;
use vlie_lsp_protocol::router::uinteger::check;

fn checked<T: DeserializeOwned + Serialize>(params: Value) -> bool {
    check(&serde_json::from_value::<T>(params).unwrap()).is_ok()
}

/// The range holds for a field at any depth, a flattened one included. A
/// field that takes any JSON takes any number.
#[test]
fn only_a_uinteger_field_has_the_range_of_one() {
    for (number, valid) in [
        (0_u32, true),
        (2_147_483_647, true),
        (2_147_483_648, false),
        (u32::MAX, false),
    ] {
        let position = json!({"line": 0, "character": number});
        let start = json!({"line": 0, "character": 0});
        assert_eq!(
            checked::<CodeActionParams>(json!({
                "textDocument": {"uri": "file:///A.java"},
                "range": {"start": start, "end": position},
                "context": {"diagnostics": []}
            })),
            valid,
            "{number}"
        );
        assert_eq!(
            checked::<CodeActionParams>(json!({
                "textDocument": {"uri": "file:///A.java"},
                "range": {"start": start, "end": start},
                "context": {"diagnostics": [{
                    "range": {"start": start, "end": position}, "message": "m"
                }]}
            })),
            valid,
            "{number}"
        );
        assert_eq!(
            checked::<FormattingOptions>(json!({"tabSize": number, "insertSpaces": true})),
            valid,
            "{number}"
        );
        assert!(checked::<ExecuteCommandParams>(
            json!({"command": "c", "arguments": [{"any": number}]})
        ));
    }
}
