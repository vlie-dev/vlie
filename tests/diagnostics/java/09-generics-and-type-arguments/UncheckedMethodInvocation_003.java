//! varies: raw array argument
//! tests: J09017 raw-array-argument
//! xlint: unchecked
//! verdict: javac 27.0.1.1 accept h=72bd6e27a1b8be00 compiler.warn.unchecked.meth.invocation.applied(-,kindname.method)@11:14 compiler.warn.prob.found.req(compiler.misc.unchecked.assign,-)@11:15
class Calls {
    @SuppressWarnings("unchecked")
    static <N> void types(Class<N>... types) {}

    @SuppressWarnings("rawtypes")
    void run(Class[] raw) {
        types(raw);
        //~^ J09017 raw-array-argument
        //~^^ J09011 invocation-argument
    }
}
