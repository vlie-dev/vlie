//! xlint: unchecked
//! verdict: javac 27.0.1.1 accept h=cd9fe7c641218738 compiler.warn.unchecked.meth.invocation.applied(-,kindname.method)@10:13 compiler.warn.prob.found.req(compiler.misc.unchecked.assign,-)@10:35
@SuppressWarnings("rawtypes")
class Calls {
    class X<T> {}

    <T> void pair(X<T> x, T t) {}

    void run() {
        pair(new X<X<Integer>>(), new X());
        //~^ J09017 inferred-formal
        //~^^ J09011 invocation-argument
    }
}
