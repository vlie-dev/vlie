//! verdict: javac 27.0.1.1 reject h=379504868b30f485 compiler.err.unreachable.stmt@17:13 compiler.err.already.defined(-,kindname.variable)@20:13 compiler.err.unreachable.stmt@30:13 compiler.err.already.defined(-,kindname.variable)@33:13
// JLS 6.3.2.3 to 6.3.2.7 read the reachable `break`s of a loop and of a
// labeled statement. A `break` after an exhaustive switch whose arms all
// throw is unreachable (JLS 14.11.2, 14.22), so it doesn't stop either from
// introducing its pattern variable.
sealed interface S permits E {}

enum E implements S { A, B }

class C {
    void loop(S s, Object o) {
        while (!(o instanceof String str)) {
            switch (s) {
                case E.A -> throw new IllegalStateException();
                case E.B -> throw new IllegalArgumentException();
            }
            break;
//~^ J20001
        }
        int str = 0;
//~^ J05005 local-redeclares-pattern-past-unreachable-break
    }

    void labeled(S s, Object o) {
        done: if (!(o instanceof String text)) {
            switch (s) {
                case E.A -> throw new IllegalStateException();
                case E.B -> throw new IllegalArgumentException();
            }
            break done;
//~^ J20001
        }
        int text = 0;
//~^ J05005 local-redeclares-pattern-past-unreachable-break
    }
}
