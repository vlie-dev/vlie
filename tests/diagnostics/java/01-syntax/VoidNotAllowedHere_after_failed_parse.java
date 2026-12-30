//! tests: J01072 after-failed-parse
//! verdict: javac 27.0.1.1 reject h=438c3b9a54884680 compiler.err.void.not.allowed.here@6:12 compiler.err.void.not.allowed.here@8:21 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@8:27 compiler.err.illegal.start.of.expr@11:21
// javac rejects `void` as a parameter or cast type while it attributes,
// which it never does once the parse failed.
class Voids {
    void m(void v) {
//~^ J01072
        Object o = (void) null;
//~^ J08001
//~^^ J01072
        int x = 1 + ;
//~^ J01008
    }
}
