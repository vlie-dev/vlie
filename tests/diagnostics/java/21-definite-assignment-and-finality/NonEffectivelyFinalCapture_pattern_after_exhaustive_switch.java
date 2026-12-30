//! verdict: javac 27.0.1.1 reject h=6aedec56e6215920 compiler.err.cant.ref.non.effectively.final.var(compiler.misc.lambda,-)@20:28
// JLS 6.3.2, 14.11.2, 14.22, 4.12.4: an `if` whose abrupt branch ends in an
// enhanced switch over a sealed interface introduces its pattern variable
// into the rest of the block, so reassigning it prevents a lambda from
// capturing it (even when a field of the same name exists).
sealed interface S permits E {}

enum E implements S { A, B }

class C {
    String str;

    void f(S s, Object o) {
        if (!(o instanceof String str)) {
            switch (s) {
                case E.A -> throw new IllegalStateException();
                case E.B -> throw new IllegalArgumentException();
            }
        }
        Runnable r = () -> str.length();
//~^ J21007 pattern-after-exhaustive-switch-reassigned
        str = "";
    }
}
