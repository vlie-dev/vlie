//! tests: J32005 markdown-comment-attached
//! expect: none
//! xlint: dangling-doc-comments
//! verdict: javac 27.0.1.1 accept h=3ec41de5d86eba95
// ===== file: Docs.java =====
/// The first line, which a Unix shell would read as a shebang.
package docs;

class Docs {
    /// A run of `///` lines,
       /// indented differently,
    /// is one comment.
    void m() {}

    //// A separator line is a Markdown comment that documents the field.
    int f;

    // A plain comment.
    /// The method's comment, after a plain one.
    void n() {
        /// In a body, never read.
        /// Two lines of it.
        int x = 1;
    }
}
