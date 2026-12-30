//! tests: J32005 local-variable-declaration
//! xlint: dangling-doc-comments
//! verdict: javac 27.0.1.1 accept h=cd1a9c4583f3f139 compiler.warn.dangling.doc.comment@8:21 compiler.warn.dangling.doc.comment@12:17 compiler.warn.dangling.doc.comment@17:20
// A declaration saves its queued comments before it attaches, also when
// the `;` that ends it follows the name with nothing between them.
class Adjacent {
    enum Annotated {
        @Deprecated /** before an annotated name */ ONE;
//                  ^ J32005 local-variable-declaration
    }

    @Deprecated /** between an annotation and the type */
//              ^ J32005 local-variable-declaration
    int field;

    void each(int[] values) {
        for (final /** among modifiers */ int value : values) { }
//                 ^ J32005 local-variable-declaration
    }
}
