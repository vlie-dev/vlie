//! tests: J24001 enum-constant-argument-reads-later-field
//! verdict: javac 27.0.1.1 reject h=7c2787faff63d9bd compiler.err.illegal.forward.ref@6:15
class C {
    void run() {
        enum L {
            X(k);
//            ^ J24001 enum-constant-argument-reads-later-field
            static final String k = "a".trim();
            L(String value) {}
        }
    }
}
