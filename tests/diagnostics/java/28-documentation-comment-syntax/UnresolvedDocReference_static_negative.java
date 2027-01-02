//! tests: J28023 type-variable-in-instance-declaration
//! expect: none
//! options: -Xdoclint:reference
//! verdict: javac 27.0.1.1 accept h=6227af4038a3faa8
/** Holds. */
class Negative<T> {
    /** {@link T} */
    int field;

    /** {@link T} {@link M} */
    <M> void method() {}

    /** {@link M} */
    static <M> void own() {}

    /** {@link T} */
    class Inner {}

    /** {@link Hidden} */
    static class Nested<Hidden> {}

    interface Face<F> {
        /** {@link F} */
        void method();
    }
}
