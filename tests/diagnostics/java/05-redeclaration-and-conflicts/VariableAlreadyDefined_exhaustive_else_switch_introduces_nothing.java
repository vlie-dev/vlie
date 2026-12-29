//! tests: J05005 exhaustive-else-switch-introduces-nothing
//! verdict: javac 27.0.1.1 reject h=a5b890a3ad642e20 compiler.err.unreachable.stmt@19:13
// JLS 6.3.2.2: an `if` introduces nothing when neither branch can complete
// normally, so the local after it is only unreachable.
sealed interface S permits E {}

enum E implements S { A, B }

class C {
    void f(S s, Object o) {
        if (!(o instanceof String str)) {
            return;
        } else {
            switch (s) {
                case E.A -> throw new IllegalStateException();
                case E.B -> throw new IllegalArgumentException();
            }
        }
        int str = 0;
//~^ J20001 exhaustive-else-switch-introduces-nothing
    }
}
