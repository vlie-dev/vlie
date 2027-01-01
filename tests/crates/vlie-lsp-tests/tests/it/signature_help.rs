// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use serde_json::{Value, json};

use crate::session::session_on;

/// The label of the active signature and its active parameter at the `|` of
/// each of `calls`, as a client that takes `null` reads them.
async fn marked(declared: &str, calls: &[&str]) -> Vec<(String, Value)> {
    let marked: String = calls
        .iter()
        .enumerate()
        .map(|(index, call)| format!("fun f{index}() {{ {call} }}\n"))
        .collect();
    let text = format!("{declared}\n{}", marked.replace('|', ""));
    let capabilities = json!({"textDocument": {"signatureHelp": {"signatureInformation": {
        "activeParameterSupport": true,
        "noActiveParameterSupport": true
    }}}});
    let (mut client, _workspace, uris) = session_on(&[("A.kt", &text)], capabilities).await;
    let first = declared.matches('\n').count() + 1;
    let mut found = Vec::new();
    for (index, line) in marked.lines().enumerate() {
        let character = line.find('|').expect("a cursor in each call");
        let position = json!({"line": first + index, "character": character});
        let help = client
            .request(
                index as i64 + 2,
                "textDocument/signatureHelp",
                json!({"textDocument": {"uri": uris[0]}, "position": position}),
            )
            .await;
        let result = &help["result"];
        let active = result["activeSignature"]
            .as_u64()
            .expect("an active signature") as usize;
        let signature = &result["signatures"][active];
        let label = signature["label"].as_str().expect("a label").to_owned();
        found.push((label, signature["activeParameter"].clone()));
    }
    found
}

/// REQ-8777, REQ-9878: a client is told the overload and the parameter that
/// a Kotlin call's written arguments, their names and its lambda give, and
/// `null` where no parameter takes the argument at the cursor.
#[tokio::test]
async fn an_unfinished_kotlin_call_marks_what_its_arguments_give() {
    let declared = "fun r(block: () -> Unit) {}\nfun r(a: Int, block: () -> Unit) {}\n\
                    fun n(a: Int, b: Int = 0) {}\nfun v(vararg xs: Int) {}";
    let cases = [
        ("r(|) {}", "r(block: () -> Unit)", json!(null)),
        ("r(|1) {}", "r(a: Int, block: () -> Unit)", json!(0)),
        ("n(1, |)", "n(a: Int, b: Int)", json!(1)),
        ("n(b = 1, a = |2)", "n(a: Int, b: Int)", json!(0)),
        ("n(b = 1, |)", "n(a: Int, b: Int)", json!(null)),
        ("n(no = |1)", "n(a: Int, b: Int)", json!(null)),
        ("v(1, 2, |3)", "v(vararg xs: Int)", json!(0)),
        ("v(no = |1)", "v(vararg xs: Int)", json!(null)),
    ];
    let calls = cases.each_ref().map(|(call, ..)| *call);
    let found = marked(declared, &calls).await;
    for ((call, label, parameter), found) in cases.into_iter().zip(found) {
        assert_eq!(found, (label.to_owned(), parameter), "{call}");
    }
}
