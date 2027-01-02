//! tests: J28023 reachable-inner-class
//! expect: none
//! options: -Xdoclint:reference
//! verdict: javac 27.0.1.1 accept h=54f9bb92ca441415
/** Holds. */
class Negative {
    /** {@link Inner} {@link Inner#field} {@link Generic.Inner} {@link Generic} */
    static int field;

    class Inner {
        int field;
    }

    static class Generic<T> {
        /** {@link Inner} */
        int field;

        /** {@link Nested} {@link Generic.Inner} */
        static void method() {}

        class Inner {}

        static class Nested {}
    }
}
