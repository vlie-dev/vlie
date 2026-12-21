//! tests: J01104 unqualified-call-with-arguments
//! verdict: javac 25.0.5 reject h=152a021276d49c75 compiler.err.invalid.yield@8:13
class Steps {
    void yield(int a, int b) {}

    void run() {
        while (true) {
            yield(1, 2);
//          ^^^^^ J01104 unqualified-call-with-arguments
        }
    }
}
