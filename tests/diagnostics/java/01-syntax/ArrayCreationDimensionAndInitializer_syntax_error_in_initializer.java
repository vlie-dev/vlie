//! tests: J01078 syntax-error-in-initializer
//! verdict: javac 27.0.1.1 reject h=4f103c017b42c9e9 compiler.err.illegal.start.of.expr@7:35
// javac checks the size and the initializer once it has read the
// initializer, so the syntax error inside it hides the check.
class Arrays {
    void m() {
        int[] a = new int[1] {1 + , 2};
//                                ^ J01008
    }
}
