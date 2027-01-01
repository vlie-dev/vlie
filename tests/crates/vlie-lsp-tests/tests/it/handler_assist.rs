// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use serde_json::json;

use gen_lsp_types::ParameterInformationLabel;
use vlie_lsp::capabilities::Negotiated;
use vlie_lsp::assist::{parameters, signature_help};

#[test]
fn label_offsets_count_in_utf16_units() {
    let label = "f(é😀: Int, b: Int)";
    let first = label.find(',').unwrap() as u32;
    let second = label.find("b: Int").unwrap() as u32;
    let end = label.find(')').unwrap() as u32;
    let ranges = [(2, first), (second, end)];
    let encoded = parameters(label, &ranges, true);
    assert_eq!(encoded[0].label, ParameterInformationLabel::Tuple((2, 10)));
    assert_eq!(encoded[1].label, ParameterInformationLabel::Tuple((12, 18)));
    let plain = parameters(label, &ranges, false);
    assert_eq!(
        plain[0].label,
        ParameterInformationLabel::String("é😀: Int".into())
    );
}

/// REQ-8777, REQ-9878: each overload marks the parameter it passes the
/// argument at the cursor to, for a client that declares
/// `activeParameterSupport`; any other gets the active overload's alone.
#[test]
fn each_overload_marks_its_own_active_parameter() {
    let text = "fun g(a: Int, b: Int) {}\nfun g(b: Int, a: Int, c: Int) {}\nfun g() {}\n\
                fun f() { g(b = 1, a = 2) }\n";
    let mut db = vlie_salsa::TestDb::new();
    let file = db.add_kotlin(text).0;
    db.seal_workspace();
    let at = u32::try_from(text.find("1, a").unwrap()).unwrap();
    let help = vlie_ide_signature::signature_help(db.db(), file, at.into()).unwrap();
    for (support, each, active) in [
        (
            json!({"activeParameterSupport": true}),
            [json!(1), json!(0), json!(null)],
            json!(null),
        ),
        (json!({}), [json!(null), json!(null), json!(null)], json!(1)),
    ] {
        let capabilities = json!({"textDocument": {"signatureHelp": {
            "signatureInformation": support
        }}});
        let negotiated = Negotiated::of(&capabilities);
        let shown = signature_help(help.clone(), &negotiated);
        let shown = serde_json::to_value(shown).unwrap();
        assert_eq!(shown["activeSignature"], json!(0), "{shown}");
        let found =
            [0, 1, 2].map(|index| shown["signatures"][index]["activeParameter"].clone());
        assert_eq!(found, each, "{shown}");
        assert_eq!(shown["activeParameter"], active, "{shown}");
    }
}
