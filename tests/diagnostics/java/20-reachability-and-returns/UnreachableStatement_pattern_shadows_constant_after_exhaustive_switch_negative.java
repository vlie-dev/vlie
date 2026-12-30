//! tests: J20001 pattern-shadows-constant-after-exhaustive-switch
//! expect: none
//! verdict: javac 27.0.1.1 accept h=82d9bd96b88bdc40
// JLS 6.3.2, 14.11.2, 14.22, 15.29: a pattern variable introduced after an
// enhanced switch over a sealed interface shadows a `static final boolean`
// constant field of the same name, so `while (flag) {}` is not a constant-true
// loop and the statement after it is reachable.
sealed interface S permits E {}

enum E implements S { A, B }

class C {
    static final boolean flag = true;

    int f(S s, Object o) {
        if (!(o instanceof Boolean flag)) {
            switch (s) {
                case E.A -> throw new IllegalStateException();
                case E.B -> throw new IllegalArgumentException();
            }
        }
        while (flag) {}
        return 1;
    }
}
