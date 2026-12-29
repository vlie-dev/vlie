//! verdict: javac 27.0.1.1 reject h=7e27d7c2f2a949a2 compiler.err.not.stmt@4:9 compiler.err.not.stmt@5:9
class A {
    void m(int a, boolean b) {
        -a; //~ J01073 unary-operator-expression
        !b; //~ J01073 unary-operator-expression
    }
}
