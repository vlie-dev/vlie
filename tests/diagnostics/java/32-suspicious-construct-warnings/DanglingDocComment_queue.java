//! tests: J32005 comment-queue-across-declarations
//! xlint: dangling-doc-comments
//! verdict: javac 27.0.1.1 accept h=dbf7f9b2eb8a7a3d compiler.warn.dangling.doc.comment@15:17 compiler.warn.dangling.doc.comment@23:17 compiler.warn.dangling.doc.comment@41:20 compiler.warn.dangling.doc.comment@43:14 compiler.warn.dangling.doc.comment@45:23 compiler.warn.dangling.doc.comment@47:30 compiler.warn.dangling.doc.comment@50:15 compiler.warn.dangling.doc.comment@50:36 compiler.warn.dangling.doc.comment@56:16 compiler.warn.dangling.doc.comment@61:17 compiler.warn.dangling.doc.comment@66:16 compiler.warn.dangling.doc.comment@73:25
// javac keeps the comments it has read until a statement or a brace drops
// them or a declaration saves them, wherever the two stand.
class Queue {
    void selector() {
        switch (new Object() /** dropped */ {
            /** documents n */
            int n() { return 1; }
        }.n()) {
            case 1:
                class L {}
        }
        switch (/** in the selector */ 1) {
//              ^ J32005 comment-queue-across-declarations
            case 1:
                class M {}
        }
    }

    void expression(int k) {
        int z = /** queued before a switch expression */ switch (k) {
//              ^ J32005 comment-queue-across-declarations
            case 1:
                class L {}
                yield 1;
            default:
                yield 0;
        };
        k = /** dropped by the earlier group */ switch (k) {
            case 1:
                yield 1;
            default:
                class M {}
                yield 0;
        };
    }

    void declarators() throws Exception {
        for (int i /** in a for initializer */ = 0; i < 1; i++) {}
//                 ^ J32005 comment-queue-across-declarations
        for (/** before a for variable */ int i = 0; i < 1; i++) {}
//           ^ J32005 comment-queue-across-declarations
        for (String s /** in a for-each */ : new String[0]) {}
//                    ^ J32005 comment-queue-across-declarations
        try (AutoCloseable r /** in a resource */ = null) {}
//                           ^ J32005 comment-queue-across-declarations
        /** documents a */
        int a /** first name */, b /** second name */;
//            ^ J32005 comment-queue-across-declarations
//                                 ^ J32005 comment-queue-across-declarations
    }

    class Replaced /** replaced by the next save */ {
        void f /** in the header */ () {}
//             ^ J32005 comment-queue-across-declarations
    }

    @interface An {
        int v() /** before default */ default 1;
//              ^ J32005 comment-queue-across-declarations
    }

    enum Arguments {
        ONE(1) /** after arguments */
//             ^ J32005 comment-queue-across-declarations
        ;
        Arguments(int i) {}
    }

    enum Annotated {
        @Deprecated ONE /** after an annotated name */, TWO
//                      ^ J32005 comment-queue-across-declarations
    }

    int last;
}
