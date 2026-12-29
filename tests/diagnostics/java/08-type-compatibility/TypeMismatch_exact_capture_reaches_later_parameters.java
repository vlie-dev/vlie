//! tests: J08001 exact-capture-reaches-later-parameters
//! verdict: javac 27.0.1.1 reject h=00bbd9c9c2b6da14 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@28:38
// The capture of `? super Object` has one type for both bounds and is that
// type. javac's `Types.capture` decides it for one parameter after another, so
// `B extends A` declared after `A` reads `Object` for its bound and is `Object`
// too, while one declared before `A` is bounded by the capture of `A` and stays
// a capture (JLS 5.1.10).
class ExactCaptures {
    static class Later<A, B extends A> {}

    static class Earlier<B extends A, A> {}

    static class Third<A, B extends A, C extends B> {}

    void later(Later<? super Object, ? super Object> from) {
        Later<Object, Object> to = from;
    }

    void third(Third<? super Object, ? super Object, ? super Object> from) {
        Third<Object, Object, Object> to = from;
    }

    void earlierVariable(Earlier<?, ? super Object> from) {
        Earlier<?, Object> to = from;
    }

    void earlier(Earlier<? super Object, ? super Object> from) {
        Earlier<Object, Object> to = from;
                                  // ^^^^ J08001 exact-capture-reaches-later-parameters
    }
}
