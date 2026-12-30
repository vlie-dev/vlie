//! verdict: javac 27.0.1.1 reject h=0bb5a5d821695750 compiler.err.prob.found.req(compiler.misc.incompatible.arg.types.in.mref,-)@14:17 compiler.err.prob.found.req(compiler.misc.incompatible.arg.types.in.mref,-)@16:15
class References {
    interface Sink<X> {
        void accept(X x);
    }

    void g(String s, Integer i) { }
    void g(Integer i, String s) { }

    <Z> void generic(Sink<Z> sink) { }
    void plain(Sink<String> sink) { }

    void test() {
        generic(this::g);
        //~^ J08034 inexact-reference-arity
        plain(this::g);
        //~^ J08034 inexact-reference-arity
    }
}
