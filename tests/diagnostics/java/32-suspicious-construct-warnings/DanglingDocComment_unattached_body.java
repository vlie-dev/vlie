//! tests: J32005 comment-before-unattached-body
//! xlint: dangling-doc-comments
//! verdict: javac 27.0.1.1 accept h=a1bae0c6c5764a09 compiler.warn.dangling.doc.comment@16:13
// javac drops the queued comments at the `{` of an anonymous class body and
// of an initializer block, which have no declaration to take them.
class Unattached {
    static /** in a static initializer */ {}
    /** before an instance initializer */
    /** and another */
    {}
    Object field = new Object() /** before an anonymous body */ {};
    int after;

    void m() {
        Object o = new Object() /** in a method */ {
            /** first */
//          ^ J32005 comment-before-unattached-body
            /** documents f */
            void f() {}
        };
    }
}
