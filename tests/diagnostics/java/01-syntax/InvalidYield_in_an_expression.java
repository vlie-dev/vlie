//! tests: J01104 unqualified-call-in-an-expression
//! verdict: javac 25.0.5 reject h=5d94366cddb26f37 compiler.err.invalid.yield@9:17
class Steps {
    int yield(int a) {
        return a;
    }

    void run() {
        int x = yield(3);
//              ^^^^^ J01104 unqualified-call-in-an-expression
    }
}
