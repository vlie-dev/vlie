//! verdict: javac 27.0.1.1 reject h=0c9d5b45c63150d6 compiler.err.duplicate.case.label@6:60
class D {
    static final int K = 2;

    void f(byte b) {
        switch (b) { case -1: break; case (byte) 3: break; case K + 1: break; }
//                                                         ^^^^^^^^^^ J22004 constant-expression-labels
    }
}
