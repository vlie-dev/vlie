//! tests: J01065 nested-switch-other-style
//! expect: none
//! verdict: javac 25.0.5 accept h=0c3955c2633a71a5
class Foo {
    void f(int x, int y) {
        switch (x) {
            case 1 -> {
                switch (y) {
                    case 2: break;
                    default: break;
                }
            }
            default -> {}
        }
    }
}
