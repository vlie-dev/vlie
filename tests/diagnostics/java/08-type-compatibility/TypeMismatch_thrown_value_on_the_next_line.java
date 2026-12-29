//! tests: J08001 thrown-value-on-the-next-line
//! verdict: javac 27.0.1.1 reject h=f5770734aad90bc3 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@6:9 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@12:9
// javac checks a thrown value against `Throwable` at the `throw` statement.
class Main {
    void literal() {
        throw
            1;
//~^ J08001
    }

    void sameLine() {
        throw "text";
//~^ J08001
    }
}
