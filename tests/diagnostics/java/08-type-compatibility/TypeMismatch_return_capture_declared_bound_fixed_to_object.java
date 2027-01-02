//! varies: the return capture's declared bound becomes Object when the target fixes the sibling argument
//! tests: J08001 capture-metadata-fixation-near-miss
//! verdict: javac 27.0.1.1 reject h=2065ecdc80eaea3f compiler.err.prob.found.req(compiler.misc.infer.no.conforming.instance.exists,-)@13:49
class ReturnCaptureMetadata {
    interface Left {}
    interface Right {}
    static class Pair<A, B extends A> {}

    static native <T> Pair<T, ? extends Right> make();

    static void use() {
        Pair<Object, ? extends Right> right = make();
        Pair<Object, ? extends Left> left = make(); //~ J08001 capture-metadata-fixation
        Pair<Right, ? extends Right> bounded = make();
        Pair<Object, ?> star = make();
    }
}
