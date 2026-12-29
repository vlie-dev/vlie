//! tests: J32005 local-variable-declaration
//! xlint: dangling-doc-comments
//! verdict: javac 27.0.1.1 accept h=3ebdf182958d9ef4 compiler.warn.dangling.doc.comment@11:14 compiler.warn.dangling.doc.comment@13:14 compiler.warn.dangling.doc.comment@17:5 compiler.warn.dangling.doc.comment@22:14 compiler.warn.dangling.doc.comment@24:14 compiler.warn.dangling.doc.comment@30:17 compiler.warn.dangling.doc.comment@35:18
// javac drops the comments queued in a block statement once it ends, but a
// local variable declaration saves them first, once it has read each
// declarator's name: one after a name dangles, and none before the
// declaration, in its last initializer or in another statement does.
// `/**/` is a documentation comment too, and so is one opened with more
// stars, before a constructor's body.
class Locals {
    int field/**/;
//           ^ J32005 local-variable-declaration
    int stars/****/;
//           ^ J32005 local-variable-declaration

    Locals()
    /*** before the body ***/ {
//  ^ J32005 local-variable-declaration
    }

    void m() {
        int a/** after a name */;
//           ^ J32005 local-variable-declaration
        int b/**/;
//           ^ J32005 local-variable-declaration
        /** first */
        /** documents c */
        int c;
        int d = /** in the last initializer */ 1;
        int e = /** before a later declarator */ 1, f;
//              ^ J32005 local-variable-declaration
        /** before a statement */
        System.out.println(d + e);
        Runnable r = () -> {
            int g/** in a lambda */;
//               ^ J32005 local-variable-declaration
        };
        /* a plain comment */ int h;
    }
}
