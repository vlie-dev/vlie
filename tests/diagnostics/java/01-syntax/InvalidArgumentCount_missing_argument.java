//! tests: J11001 missing-argument
//! verdict: javac 27.0.1.1 reject h=97756eb7f35485e6 compiler.err.illegal.start.of.expr@7:16 compiler.err.illegal.start.of.expr@8:13 compiler.err.illegal.start.of.expr@9:18 compiler.err.illegal.start.of.expr@10:23
class A {
    A(int x) {}
    void one(int a) {}
    void calls() {
        one(1, ); //~ J01008 missing-argument
        one(, 1); //~ J01008
        new A(1, ); //~ J01008
        new Object(1, ); //~ J01008
    }
}
