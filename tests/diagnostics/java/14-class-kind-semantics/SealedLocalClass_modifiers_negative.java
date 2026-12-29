//! tests: J14029 other-local-class-modifiers
//! expect: none
//! verdict: javac 27.0.1.1 accept h=16129931787c012a
class Outer {
    void build() {
        final class Shape { }
        abstract class Part { }
        int sealed = 1;
        sealed++;
        sealed = sealed + 1;
    }
}
