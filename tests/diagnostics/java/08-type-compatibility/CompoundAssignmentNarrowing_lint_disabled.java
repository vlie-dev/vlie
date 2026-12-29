//! tests: J08012 lint-disabled
//! expect: none
//! verdict: javac 27.0.1.1 accept h=1f028ad096cbeb5e
class CompoundAssignmentNarrowingLintDisabled {
    void f(byte b, long n) {
        b += n;
    }
}
