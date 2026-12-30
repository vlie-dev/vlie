//! tests: J32005 field-initializer
//! xlint: dangling-doc-comments
//! verdict: javac 27.0.1.1 accept h=e2c66e21ce714fa5 compiler.warn.dangling.doc.comment@6:9 compiler.warn.dangling.doc.comment@9:9
class Followed {
    String[] values = new String[] {
        /** read when the next declaration is */
//      ^ J32005 field-initializer
        "x",
        /***/
//      ^ J32005 field-initializer
        "y"
    };

    Object next;
}

class Last {
    String[] values = {
        /** never read, no declaration follows */
        "x",
        /***/
        "y"
    };
}
