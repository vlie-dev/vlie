//! tests: J28017 markdown-inline-tag-never-closed
//! xlint: -Xdoclint
//! verdict: javac 27.0.1.1 reject h=7181d155b262e26c compiler.err.dc.unterminated.inline.tag@6:24 compiler.err.dc.unterminated.inline.tag@11:26
/// Checks.
interface Checks {
    /// Doc {@code value
    //~^ J28017 markdown-inline-tag-never-closed
    int A = 1;

    /// Doc on two lines,
    /// with {@link Object
    //~^ J28017 markdown-inline-tag-never-closed
    int B = 2;
}
