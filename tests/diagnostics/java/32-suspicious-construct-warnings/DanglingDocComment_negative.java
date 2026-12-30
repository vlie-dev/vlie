//! tests: J32005 attached-in-body-or-trailing
//! expect: none
//! xlint: dangling-doc-comments
//! verdict: javac 27.0.1.1 accept h=957d6718b7bbf97b
class Docs {
    /** field */ @Deprecated
    int f;
    // line
    /** before line comment */
    // between
    int h;
    /** before block */ /* plain */ int k;
    /** generic */ <T> void g() {}
    /** initializer */ static {}
    void m() {
        /** one */
        /** two */
        class L {}
        /** in body */
        int x = 1;
        Runnable r = () -> {
            /** lambda */
        };
    }
    enum E { A, B /** constants end */ }
    int after;
    /** trailing */
}
/** end of file */
