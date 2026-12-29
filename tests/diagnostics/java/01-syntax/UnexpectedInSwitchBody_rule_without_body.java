//! verdict: javac 25.0.5 reject h=4bc1de6d065fd6f6 compiler.err.switch.case.unexpected.statement@5:24 compiler.err.illegal.start.of.stmt@10:24
class A {
    void m(int i) {
        switch (i) {
            default -> ; //~ J01042
        }
    }
    void n(int i) {
        switch (i) {
            default -> } //~ J01042
    }
}
