//! verdict: javac 27.0.1.1 reject h=e1b6fca95f9d7732 compiler.err.cant.resolve.location(compiler.misc.location,kindname.variable)@18:9 compiler.err.cant.resolve.location(compiler.misc.location,kindname.variable)@29:9 compiler.err.cant.resolve.location(compiler.misc.location,kindname.variable)@42:9
// JLS 6.3.2, 14.11.2, 14.22: a legacy enum switch statement with no `default`
// is not enhanced and can complete normally, and an enhanced switch with a
// completing arm or reachable `break` can complete normally too, so none of
// them introduces the pattern variable after the `if`.
sealed interface S permits E {}

enum E implements S { A, B }

class C {
    void legacyEnumSwitch(E e, Object o) {
        if (!(o instanceof String str)) {
            switch (e) {
                case A -> throw new IllegalStateException();
                case B -> throw new IllegalArgumentException();
            }
        }
        str.length();
//~^ J06004 pattern-after-completing-switch
    }

    void completingArm(S s, Object o) {
        if (!(o instanceof String str)) {
            switch (s) {
                case E.A -> throw new IllegalStateException();
                case E.B -> {}
            }
        }
        str.length();
//~^ J06004 pattern-after-completing-switch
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
        str.length();
//~^ J06004 pattern-after-completing-switch
    }
}
