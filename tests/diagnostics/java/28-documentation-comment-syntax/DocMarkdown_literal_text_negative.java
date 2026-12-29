//! tests: J28001 markdown-plain-ampersand-and-angle
//! tests: J28005 markdown-plain-ampersand-and-angle
//! tests: J28017 markdown-code-is-literal
//! expect: none
//! xlint: -Xdoclint
//! verdict: javac 27.0.1.1 accept h=1c2f3fcb2b1be3c3
/// Checks.
interface Checks {
    /// Fish & chips, a < b, <unknown> and &bogus; are text.
    int A = 1;

    /// A span `{@code never closed` and an escaped \{@code brace.
    int B = 2;

    /// A fence:
    /// ```
    /// {@link Never closed
    /// <div>
    /// ```
    int C = 3;

    /// An indented block:
    ///
    ///     {@code never closed
    ///     &nope;
    ///
    /// Text after it.
    int D = 4;

    /// - a list item with `{@link span}`
    /// > a quote with {@code done}
    int E = 5;
}
