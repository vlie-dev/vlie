//! verdict: javac 27.0.1.1 reject h=b196bae16efc6d24 compiler.err.prob.found.req(compiler.misc.possible.loss.of.precision,-)@3:35
class A {
    void idx(int[] a) { int v = a[1L]; }
//                                ^^ J08002 long-array-index
}
