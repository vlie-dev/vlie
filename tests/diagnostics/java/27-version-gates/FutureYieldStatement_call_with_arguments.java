//! release: 13
//! tests: J27018 unqualified-call-with-arguments-below-release-14
//! verdict: javac 27.0.1.1 accept h=7b93ea614a3e61d0 compiler.warn.invalid.yield@8:9
class Steps {
    void yield(int a, int b) {}

    void run() {
        yield(1, 2);
//      ^^^^^ J27018 unqualified-call-with-arguments-below-release-14
    }
}
