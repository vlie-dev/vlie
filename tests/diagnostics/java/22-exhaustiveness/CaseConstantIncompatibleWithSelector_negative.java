//! tests: J22013 qualified-enum-constant-on-object
//! expect: none
//! verdict: javac 27.0.1.1 accept h=070448a64b22c1b0
class T {
    enum E { A }
    void a(Object o) {
        switch (o) {
            case E.A -> {}
            default -> {}
        }
    }
}
