//! tests: J01104 unqualified-call-without-arguments
//! verdict: javac 25.0.5 reject h=7865122e38a1674e compiler.err.invalid.yield@7:9
class Steps {
    void yield() {}

    void run() {
        yield();
//      ^^^^^ J01104 unqualified-call-without-arguments
    }
}
