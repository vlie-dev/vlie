// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The members a Kotlin mapped type gives the classes that extend it.

use vlie_common::Language;
use vlie_gold::GoldWriter;

#[test]
fn a_bare_message_reads_throwable_message_in_an_exception_subclass() {
    let source = r#"open class Failure(val code: Int) : RuntimeException("x")
class Sub : Failure(1) {
    fun text(): String = "$message"
    fun missing(): String = "$nothing"
}
class Direct : RuntimeException("x") {
    fun text(): String = "$message"
}
"#;
    let writer = GoldWriter::try_new(source, "failure.kt", Language::Kotlin)
        .expect("the source builds a test database");

    let diagnostics = vlie_analysis::all_diagnostics(writer.test_db().db(), writer.primary_file());

    let reported: Vec<String> = diagnostics
        .iter()
        .map(|d| format!("{} {}", d.code(), writer.start_of(d)))
        .collect();
    // Only the name no class declares is unresolved, as kotlinc 2.4.20 says.
    assert_eq!(reported, ["K06004 4:31"]);
}
