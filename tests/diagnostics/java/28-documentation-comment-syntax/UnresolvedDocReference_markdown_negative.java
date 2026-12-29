//! tests: J28023 markdown-link-not-a-reference
//! expect: none
//! options: -Xdoclint:reference
//! verdict: javac 27.0.1.1 accept h=7ba22498f14a8206

/// Holds [String], [String#length()], [int\[\]][java.util.Arrays#sort(int\[\])],
/// [a page](https://example.com), [a text][page], `[Missing]`, \[Gone],
/// [not a reference] and [String][].
///
/// [page]: https://example.com
///
///     [InCode]
class UnresolvedDocReferenceMarkdownNegative {}
