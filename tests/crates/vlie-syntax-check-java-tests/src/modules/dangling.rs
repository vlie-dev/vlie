// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use rowan::TextRange;
use vlie_core::TargetVersions;
use vlie_diagnostics::{Diagnostic, DiagnosticKind};

use crate::modules::{end_of, offset_of, run_check, slice};

const CHECK: &str = "JDanglingDocComment";

fn dangling(source: &str) -> Vec<Diagnostic> {
    run_check(
        source,
        CHECK,
        DiagnosticKind::DanglingDocComment,
        TargetVersions::default(),
    )
}

fn assert_dangling(source: &str, expected: &[&str]) {
    let diagnostics = dangling(source);
    let actual: Vec<&str> = diagnostics.iter().map(|d| slice(source, d.range)).collect();
    assert_eq!(actual, expected, "{source}");
}

#[test]
fn all_five_type_declarations_report_header_and_superseded_comments() {
    for (decl, header_form) in [
        ("class A {}", "class A /** header */ {}"),
        ("interface A {}", "interface A /** header */ {}"),
        ("enum A {}", "enum A /** header */ {}"),
        ("record A(int x) {}", "record A(int x) /** header */ {}"),
        ("@interface A {}", "@interface A /** header */ {}"),
    ] {
        let primary_only = format!("/** primary */ {decl}");
        assert_dangling(&primary_only, &[]);

        let superseded = format!("/** old */ /** primary */ {decl}");
        assert_dangling(&superseded, &["/** old */"]);

        assert_dangling(header_form, &["/** header */"]);

        let primary_and_header = format!("/** primary */ {header_form}");
        assert_dangling(&primary_and_header, &["/** header */"]);

        let annotated_mid = format!("@Deprecated /** mid */ {decl}");
        assert_dangling(&annotated_mid, &["/** mid */"]);

        let primary_annotated_mid = format!("/** primary */ @Deprecated /** mid */ {decl}");
        assert_dangling(&primary_annotated_mid, &["/** mid */"]);
    }

    assert_dangling("record A(/** header */ int x) {}", &["/** header */"]);
    assert_dangling("class /** header */ A {}", &["/** header */"]);
    assert_dangling("interface /** header */ A {}", &["/** header */"]);
    assert_dangling("enum /** header */ A {}", &["/** header */"]);
    assert_dangling("@interface /** header */ A {}", &["/** header */"]);
}

#[test]
fn nested_declarations_overwrite_saved_slot_only_when_inner_has_comments() {
    // Both outer and inner have `primary == None`, and the inner declaration
    // saves its own dangling comment under `None`, replacing the outer slot.
    assert_dangling(
        "class A /** outer */ { void f /** inner */ () {} }",
        &["/** inner */"],
    );

    // When the inner declaration has no queued comments, `Save(None)` does not
    // overwrite the outer slot, so the outer comment survives to attach.
    assert_dangling("class A /** outer */ { void f() {} }", &["/** outer */"]);

    // When the outer declaration has its own primary doc comment, its saved
    // slot is keyed by `Some(primary)` rather than `None`, so both report.
    assert_dangling(
        "/** doc */ class A /** outer */ { void f /** inner */ () {} }",
        &["/** outer */", "/** inner */"],
    );

    // Nested classes follow the same overwrite vs non-overwrite rule.
    assert_dangling(
        "class A /** outer */ { class B /** inner */ {} }",
        &["/** inner */"],
    );
    assert_dangling("class A /** outer */ { class B {} }", &["/** outer */"]);
    assert_dangling(
        "/** doc */ class A /** outer */ { class B /** inner */ {} }",
        &["/** outer */", "/** inner */"],
    );
}

#[test]
fn method_and_constructor_signatures_save_at_block_semicolon_or_default() {
    assert_dangling("class A { /** primary */ void f() {} }", &[]);
    assert_dangling(
        "class A { /** old */ /** primary */ void f() {} }",
        &["/** old */"],
    );
    assert_dangling(
        "class A { void f /** a */ () /** b */ {} }",
        &["/** a */", "/** b */"],
    );

    // Abstract and interface methods save at `;`.
    assert_dangling(
        "abstract class A { abstract void f() /** c */; }",
        &["/** c */"],
    );
    assert_dangling("interface A { void /** c */ f(); }", &["/** c */"]);

    // Annotation element with a default value saves at `default`.
    assert_dangling(
        "@interface A { int v() /** c */ default 1; }",
        &["/** c */"],
    );
    assert_dangling(
        "@interface A { /** old */ /** p */ int v() /** mid */ default 1; }",
        &["/** old */", "/** mid */"],
    );
    assert_dangling("@interface A { int v() default /** after */ 1; }", &[]);

    // Regular constructors and compact record constructors.
    assert_dangling("class A { /** p */ A() {} }", &[]);
    assert_dangling("class A { /** old */ /** p */ A() {} }", &["/** old */"]);
    assert_dangling("class A { A /** c */ () {} }", &["/** c */"]);
    assert_dangling("record R(int x) { /** p */ R {} }", &[]);
    assert_dangling("record R(int x) { R /** c */ {} }", &["/** c */"]);
    assert_dangling(
        "record R(int x) { /** old */ /** p */ R /** c */ {} }",
        &["/** old */", "/** c */"],
    );

    // A recovered method missing `{`, `;`, and `default` has no save point.
    assert_dangling("class A { void f /** c */ () }", &[]);
}

#[test]
fn enum_constant_queue_handles_args_annotations_bodies_closing_brace_and_eof() {
    // Unannotated constant drops between name and `(`, while comments inside
    // args and before `,` survive in the queue for the next constant.
    assert_dangling(
        "enum E { A /** drop */ (/** save1 */ 1) /** save2 */, B }",
        &["/** save1 */", "/** save2 */"],
    );
    assert_dangling("enum E { A /** drop */ (/** unsaved */ 1) }", &[]);
    assert_dangling("enum E { A(1), /** primary */ B }", &[]);

    // Annotated constant saves at the token after its name instead of dropping.
    assert_dangling(
        "enum E { @Deprecated A /** saved */ (1), B }",
        &["/** saved */"],
    );
    assert_dangling(
        "enum E { /** p */ @Deprecated A /** saved */ (1), B }",
        &["/** saved */"],
    );
    assert_dangling(
        "enum E { @Deprecated A /** saved */ { void m() {} } }",
        &["/** saved */"],
    );

    // Constant with anonymous class body: unannotated drops before `{`;
    // comments inside the body belong to its members.
    assert_dangling("enum E { A /** drop */ { /** p */ void m() {} } }", &[]);
    assert_dangling("enum E { A { void m /** c */ () {} } }", &["/** c */"]);

    // Constant immediately before `}` without `;`.
    assert_dangling("enum E { A /** drop */ }", &[]);
    assert_dangling("enum E { @Deprecated A /** saved */ }", &["/** saved */"]);

    // Recovered constant at EOF has no following significant token.
    assert_dangling("enum E { A", &[]);
    assert_dangling("enum E { /** old */ /** p */ A", &["/** old */"]);
    assert_dangling("enum E { @Deprecated /** mid */ A", &["/** mid */"]);
}

#[test]
fn field_declarators_handle_multi_declarators_dimensions_and_uninitialized() {
    // Multi-declarator field with primary doc comment and header comments.
    assert_dangling("class A { /** p */ int a = 1, b = 2; }", &[]);
    assert_dangling(
        "class A { /** p */ int /** mid */ a = 1, b = 2; }",
        &["/** mid */"],
    );
    assert_dangling(
        "class A { /** old */ /** p */ int a = 1, /** between */ b = 2; }",
        &["/** old */", "/** between */"],
    );

    // `save_point` skips annotated `DIMENSIONS` and raw `[]` brackets.
    assert_dangling("class A { int x @A [] /** c */ = null; }", &["/** c */"]);
    assert_dangling(
        "class A { int x @A [] @B [] /** c */ = null; }",
        &["/** c */"],
    );
    assert_dangling("class A { int x[] /** c */ = null; }", &["/** c */"]);
    assert_dangling("class A { int x[][] /** c */ = null; }", &["/** c */"]);
    assert_dangling(
        "class A { void m(int[][] a) { for (int x[] /** c */ : a) {} } }",
        &["/** c */"],
    );
    assert_dangling(
        "class A { void m(int[][] a) { for (int x @A [] /** c */ : a) {} } }",
        &["/** c */"],
    );

    // Uninitialized declarator saves and attaches at `;` in stable order.
    assert_dangling("class A { int x /** c */; }", &["/** c */"]);
    assert_dangling("class A { int x[] /** c */; }", &["/** c */"]);
    assert_dangling(
        "class A { /** p */ int x /** c */, y /** d */; }",
        &["/** c */", "/** d */"],
    );
}

#[test]
fn local_variable_declarations_differ_between_headers_and_block_statements() {
    // Inside `for` and `try` resource headers, `!holds_statements` holds, so
    // the declarator saves under `None` and reports both leading and mid comments.
    assert_dangling(
        "class A { void m() { for (/** p */ int /** mid */ i = 0; i < 1; i++) {} } }",
        &["/** p */", "/** mid */"],
    );
    assert_dangling(
        "class A { void m() { try (/** p */ AutoCloseable /** mid */ r = null) {} } }",
        &["/** p */", "/** mid */"],
    );

    // Inside a `BLOCK`, a local variable with a primary comment saves mid-header
    // comments under `Some(primary)` which no declarator attaches, while comments
    // after the variable name are saved under `None` and reported.
    assert_dangling("class A { void m() { /** p */ int x = 1; } }", &[]);
    assert_dangling(
        concat!(
            "class A { void m() { int a = 0; ",
            "/** old */ /** p */ int /** mid */ x /** after */ = 1; } }"
        ),
        &["/** after */"],
    );

    // Without a primary comment on the local variable declaration, both
    // mid-header and after-name comments are saved under `None` and reported.
    assert_dangling(
        "class A { void m() { int a = 0; int /** mid */ x /** after */ = 1; } }",
        &["/** mid */", "/** after */"],
    );

    // Multi-declarator `for` and multi-resource `try` headers report per declarator.
    assert_dangling(
        "class A { void m() { for (int a /** c1 */ = 1, b /** c2 */ = 2; ; ) {} } }",
        &["/** c1 */", "/** c2 */"],
    );
    assert_dangling(
        concat!(
            "class A { void m() { try (AutoCloseable a /** c1 */ = null; ",
            "AutoCloseable b /** c2 */ = null) {} } }"
        ),
        &["/** c1 */", "/** c2 */"],
    );

    // Uninitialized local variable inside a block still reports after-name comments.
    assert_dangling(
        "class A { void m() { int x /** after */; } }",
        &["/** after */"],
    );
}

#[test]
fn anonymous_class_bodies_and_compact_source_files() {
    // Anonymous `CLASS_BODY` drops pending comments at `{`, while member
    // declarations inside the body still report their own dangling comments.
    assert_dangling(
        "class A { Object x = new Object() /** drop */ { /** p */ int f; }; }",
        &[],
    );
    assert_dangling(
        "class A { Object x = new Object() { int f /** c */ = 1; }; }",
        &["/** c */"],
    );
    assert_dangling(
        "class A { Object m() { return new Object() /** drop */ { int f = 1; }; } }",
        &[],
    );

    // Compact source files wrap top-level members in an implicit class.
    assert_dangling("/** p */ void main() {}", &[]);
    assert_dangling("/** old */ /** p */ void main() {}", &["/** old */"]);
    assert_dangling("void main /** c */ () {}", &["/** c */"]);
}

#[test]
fn all_fourteen_keyword_and_empty_statements_drop_pending_comments() {
    // Statements whose own headers contain a `DECLARATOR` save point prove that
    // the statement keyword drops comments even without an intervening `BLOCK` drop.
    assert_dangling(
        "class A { void m() { L: /** drop */ for (int i = 0; i < 1; i++) {} } }",
        &[],
    );
    assert_dangling(
        "class A { void m(int[] a) { L: /** drop */ for (int x : a) {} } }",
        &[],
    );
    assert_dangling(
        "class A { void m() { L: /** drop */ try (AutoCloseable r = null) {} } }",
        &[],
    );

    let cases = [
        "class A { void m(boolean c) { L: /** drop */ if (c) {} } }",
        "class A { void m(boolean c) { L: /** drop */ while (c) { break; } } }",
        "class A { void m(boolean c) { L: /** drop */ do {} while (c); } }",
        "class A { void m(int n) { L: /** drop */ switch (n) { default: break; } } }",
        "class A { void m(Object o) { L: /** drop */ synchronized (o) {} } }",
        "class A { void m() { L: /** drop */ return; } }",
        "class A { void m() { L: /** drop */ throw new RuntimeException(); } }",
        "class A { void m() { while (true) { L: /** drop */ break; } } }",
        "class A { void m() { while (true) { L: /** drop */ continue; } } }",
        "class A { void m(boolean c) { L: /** drop */ assert c; } }",
        "class A { void m() { L: /** drop */ ; } }",
    ];
    for source in cases {
        assert_dangling(source, &[]);
    }
}

#[test]
fn switch_expression_does_not_drop_pending_comments() {
    // A `SWITCH_EXPR` does not drop the queue, so a comment before `switch`
    // inside a field initializer survives into the next declarator's save point.
    assert_dangling(
        "class A { int a = /** keep */ switch (0) { default -> 1; }, b = 2; }",
        &["/** keep */"],
    );

    // By contrast, a `SWITCH_STMT` drops at `switch`, and a `SWITCH_EXPR`
    // followed by no later save point leaves nothing attached.
    assert_dangling(
        "class A { int m(int n) { return /** unsaved */ switch (n) { default -> 1; }; } }",
        &[],
    );
    assert_dangling(
        "class A { void m(int n) { /** drop */ switch (n) { default -> {} } } }",
        &[],
    );
}

#[test]
fn block_and_initializer_block_drop_at_brace_boundaries() {
    // Static and instance initializer blocks drop before `{`.
    assert_dangling("class A { static /** drop */ {} }", &[]);
    assert_dangling("class A { /** drop */ static {} }", &[]);
    assert_dangling("class A { /** drop */ {} }", &[]);
    assert_dangling("class A { static /** drop */ {} int x = 1; }", &[]);

    // Empty block, before first statement, between statements, and after last.
    assert_dangling("class A { void m() { /** drop */ } }", &[]);
    assert_dangling("class A { void m() { /** drop */ int x = 1; } }", &[]);
    assert_dangling(
        "class A { void m() { int x = 1; /** drop */ int y = 2; } }",
        &[],
    );
    assert_dangling("class A { void m() { int x = 1; /** drop */ } }", &[]);
    assert_dangling(
        "class A { void m() { /** drop1 */ { /** drop2 */ } /** drop3 */ } }",
        &[],
    );
}

#[test]
fn switch_case_groups_with_local_types_and_colonless_recovery() {
    // A non-empty `SWITCH_CASE` does not drop immediately after `:`, so a
    // superseded comment before its first statement (a local class) reports.
    assert_dangling(
        "class A { void m(int n) { switch (n) { case 1: /** old */ /** p */ class L {} } } }",
        &["/** old */"],
    );
    assert_dangling(
        "class A { void m(int n) { switch (n) { case 1: /** p */ class L {} } } }",
        &[],
    );

    // After a statement in the case group, `drop_after` clears pending comments.
    assert_dangling(
        concat!(
            "class A { void m(int n) { switch (n) { ",
            "case 1: int x = 1; /** dropped */ /** p */ class L {} } } }"
        ),
        &[],
    );

    // A local variable with a primary comment as the first statement of a case
    // group saves superseded comments under `Some(primary)`, which never attaches.
    assert_dangling(
        "class A { void m(int n) { switch (n) { case 1: /** old */ /** p */ int x = 1; } } }",
        &[],
    );

    // Recovered colonless `SWITCH_CASE` returns without panicking or crashing.
    assert_dangling(
        "class A { void m(int n) { switch (n) { case 1 /** c */ } } }",
        &[],
    );
    assert_dangling(
        "class A { void m(int n) { switch (n) { default /** c */ } } }",
        &[],
    );
}

#[test]
fn comment_forms_shebang_and_file_level_positions() {
    // `/**/` starts with `/**`, which javac's dangling-doc-comments lint flags.
    assert_dangling("/**/ /** p */ class A {}", &["/**/"]);
    assert_dangling("class A /**/ {}", &["/**/"]);

    // `/***/` is a valid doc comment token and reports when dangling.
    assert_dangling("class A /***/ {}", &["/***/"]);
    assert_dangling("/***/ /** p */ class A {}", &["/***/"]);

    // `////` starts with `///`, so it is a Markdown doc comment line.
    assert_dangling("//// shebang\n/** p */ class A {}", &[]);
    assert_dangling(
        "class A {\n//// old\n/** p */ void f() {}\n}",
        &["//// old"],
    );
    assert_dangling("class A {\n//// primary\nvoid f() {}\n}", &[]);

    // A single-line `///` shebang at offset 0 is suppressed even when followed
    // by dangling block or Markdown doc comments.
    assert_dangling(
        "/// shebang\n/** dangling */ /** primary */ class A {}",
        &["/** dangling */"],
    );
    assert_dangling(
        "/// shebang\n\n/// dangling\n/** primary */ class A {}",
        &["/// dangling"],
    );
    assert_dangling(
        "/// first\n/// second\n/** primary */ class A {}",
        &["/// first"],
    );

    // Comments before `package` and `import` stay queued until a type saves them.
    assert_dangling(
        "/** before pkg */ package p; class A {}",
        &["/** before pkg */"],
    );
    assert_dangling(
        "/** before pkg */ package p; /** p */ class A {}",
        &["/** before pkg */"],
    );
    assert_dangling(
        "/** before imp */ import java.util.List; class A {}",
        &["/** before imp */"],
    );
    assert_dangling("/** package doc */ package p;", &[]);

    // Trailing doc comments before `}` have no following save point.
    assert_dangling("class A { /** before rbrace */ }", &[]);
    assert_dangling("class A { void f() {} /** before rbrace */ }", &[]);
}

#[test]
fn diagnostic_ranges_offsets_and_stage_metadata_are_exact() {
    let source = concat!(
        "/** first */ /** primary */ class A {\n",
        "    /// md1\n",
        "    /// md2\n",
        "    /** p */ int x;\n",
        "}"
    );
    let diagnostics = dangling(source);
    assert_eq!(diagnostics.len(), 2, "{diagnostics:?}");

    let first_expected = TextRange::new(
        offset_of(source, "/** first */"),
        end_of(source, "/** first */"),
    );
    assert_eq!(diagnostics[0].kind, DiagnosticKind::DanglingDocComment);
    assert_eq!(diagnostics[0].range, first_expected);
    assert_eq!(diagnostics[0].reported_at(), first_expected.start());
    assert_eq!(diagnostics[0].checked_at(), None);
    assert_eq!(diagnostics[0].javac_stage(), None);
    assert_eq!(slice(source, diagnostics[0].range), "/** first */");

    // Multi-line Markdown doc comments report at the first `///` line token only.
    let md_expected = TextRange::new(offset_of(source, "/// md1"), end_of(source, "/// md1"));
    assert_eq!(diagnostics[1].kind, DiagnosticKind::DanglingDocComment);
    assert_eq!(diagnostics[1].range, md_expected);
    assert_eq!(diagnostics[1].reported_at(), md_expected.start());
    assert_eq!(diagnostics[1].checked_at(), None);
    assert_eq!(diagnostics[1].javac_stage(), None);
    assert_eq!(slice(source, diagnostics[1].range), "/// md1");
}
