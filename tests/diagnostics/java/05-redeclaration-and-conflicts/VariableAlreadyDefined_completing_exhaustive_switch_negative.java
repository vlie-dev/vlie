//! tests: J05005 exhaustive-switch-that-can-complete
//! expect: none
//! verdict: javac 27.0.1.1 accept h=4d8403117fd91925
// JLS 14.22: an exhaustive switch still completes normally through an arm
// that does, or a reachable `break` in one, so the `if` around it introduces
// nothing and the local after it takes a free name (JLS 6.3.2).
sealed interface S permits E {}

enum E implements S { A, B }

class C {
    void completingArm(S s, Object o) {
        if (!(o instanceof String str)) {
            switch (s) {
                case E.A -> throw new IllegalStateException();
                case E.B -> {}
            }
        }
        int str = 0;
    }

    void switchBreak(S s, Object o) {
        if (!(o instanceof String str)) {
            switch (s) {
                case E.A -> throw new IllegalStateException();
                case E.B -> {
                    break;
                }
            }
        }
        int str = 0;
    }
}
