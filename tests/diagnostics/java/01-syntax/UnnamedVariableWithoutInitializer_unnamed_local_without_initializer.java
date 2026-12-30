//! verdict: javac 27.0.1.1 reject h=130f57eb8fcc2ef0 compiler.err.expected@4:14
class Unnamed {
    void f() {
        int _;
//~^ J01094 unnamed-local-without-initializer
    }
}
