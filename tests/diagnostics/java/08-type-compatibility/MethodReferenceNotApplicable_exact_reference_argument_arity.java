//! verdict: javac 27.0.1.1 reject h=5a20a55f823dbad8 compiler.err.prob.found.req(compiler.misc.invalid.mref,-)@13:17 compiler.err.prob.found.req(compiler.misc.invalid.mref,-)@15:15
class References {
    interface Sink<X> {
        void accept(X x);
    }

    void h(String s, Integer i) { }

    <Z> void generic(Sink<Z> sink) { }
    void plain(Sink<String> sink) { }

    void test() {
        generic(this::h);
        //~^ J08010 exact-reference-argument-arity
        plain(this::h);
        //~^ J08010 exact-reference-argument-arity
    }
}
