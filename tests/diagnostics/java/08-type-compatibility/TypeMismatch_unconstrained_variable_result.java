//! tests: J08001 unconstrained-variable-result-is-an-object
//! verdict: javac 27.0.1.1 reject h=0c8971de92a9a4c3 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@8:20
class T {
    static <X> X make() { return null; }

    void f() {
        var v = make();
        String s = v; //~ J08001 unconstrained-variable-result-is-an-object
    }
}
