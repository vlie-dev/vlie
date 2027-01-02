//! varies: the declared bound of the captured parameter isn't below the target's
//! verdict: javac 27.0.1.1 reject h=8649e5d95bc3d8ac compiler.err.prob.found.req(compiler.misc.infer.no.conforming.instance.exists,-)@9:59
class DeclaredBound {
    static class Single<A, B extends Number> {}

    static native <T> Single<T, ?> single(T first);

    static void assigned() {
        Single<String, ? extends Runnable> single = single("a"); //~ J08001
    }
}
