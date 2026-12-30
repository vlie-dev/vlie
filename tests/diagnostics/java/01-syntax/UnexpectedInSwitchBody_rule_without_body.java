//! verdict: javac 27.0.1.1 reject h=f2d78bcf7ef99ae7 compiler.err.switch.case.unexpected.statement@5:24 compiler.err.illegal.start.of.stmt@10:24
class A {
    void m(int i) {
        switch (i) {
            default -> ; //~ J01042 missing-switch-rule-body
        }
    }
    void n(int i) {
        switch (i) {
            default -> } //~ J01042
    }
}
