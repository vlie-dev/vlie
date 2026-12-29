//! tests: J32005 markdown-comment
//! xlint: dangling-doc-comments
//! verdict: javac 27.0.1.1 accept h=c5700f9225279afa compiler.warn.dangling.doc.comment@7:1 compiler.warn.dangling.doc.comment@13:5 compiler.warn.dangling.doc.comment@19:5 compiler.warn.dangling.doc.comment@25:5 compiler.warn.dangling.doc.comment@30:5
// ===== file: Docs.java =====
////////////////////////////////////////////////////////////////
// A licence header framed by `///` lines, as checkstyle writes it.
////////////////////////////////////////////////////////////////
//~^ J32005 markdown-comment

package docs;

class Docs {
    /// A Markdown comment that a blank line separates from the next.
    //~^ J32005 markdown-comment

    /// The method's own comment.
    void m() {}

    /** A block comment the Markdown comment below replaces. */
    //~^ J32005 markdown-comment
    /// The first line of a run,
    /// and its second.
    void n() {}

    /// A Markdown comment before a block comment.
    //~^ J32005 markdown-comment
    /** The field's own comment. */
    int f;

    ////////////////////////////////////////
    //~^ J32005 markdown-comment
    // A plain comment between two separators.
    ////////////////////////////////////////
    int g;
}
