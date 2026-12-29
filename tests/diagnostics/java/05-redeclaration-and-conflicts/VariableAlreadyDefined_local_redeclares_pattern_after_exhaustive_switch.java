//! verdict: javac 27.0.1.1 reject h=5683b15024f17dd5 compiler.err.already.defined(-,kindname.variable)@17:13
// JLS 14.11.2 and 14.22: an enhanced switch statement is exhaustive, so it
// can't complete normally by matching no label, and the `if` around it
// introduces its pattern variable into the rest of the block (JLS 6.3.2).
sealed interface S permits E {}

enum E implements S { A, B }

class C {
    void f(S s, Object o) {
        if (!(o instanceof String str)) {
            switch (s) {
                case E.A -> throw new IllegalStateException();
                case E.B -> throw new IllegalArgumentException();
            }
        }
        int str = 0;
//~^ J05005 local-redeclares-pattern-after-exhaustive-switch
    }
}
