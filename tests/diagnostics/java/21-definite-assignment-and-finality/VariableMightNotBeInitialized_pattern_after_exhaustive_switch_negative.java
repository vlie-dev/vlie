//! tests: J21001 pattern-after-exhaustive-switch-in-field-init
//! expect: none
//! verdict: javac 27.0.1.1 accept h=504517f6610a0ad4
// JLS 6.3.2, 14.11.2, 14.22, 16.9: in a constructor or initializer, an
// enhanced switch over a sealed interface both introduces a pattern variable
// that shadows a blank `final` field of the same name and completes only
// through its arms when assigning blank `final` fields.
sealed interface S permits E {}

enum E implements S { A, B }

class C {
    final String str;
    final int code;

    C(S s, Object o) {
        if (!(o instanceof String str)) {
            switch (s) {
                case E.A -> throw new IllegalStateException();
                case E.B -> throw new IllegalArgumentException();
            }
        }
        int n = str.length();
        switch (s) {
            case E.A -> {
                code = n;
            }
            case E.B -> {
                code = -n;
            }
        }
        this.str = "";
    }
}
