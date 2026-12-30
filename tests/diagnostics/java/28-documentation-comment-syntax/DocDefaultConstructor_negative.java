//! tests: J28020 declared-constructor-or-no-class
//! expect: none
//! xlint: -Xdoclint
//! verdict: javac 27.0.1.1 accept h=382c4e8110da321c
/** Checks. */
interface Checks {
    /** Shapes. */
    enum Shape {
        /** A circle. */
        CIRCLE
    }

    /**
     * A point.
     * @param x the x
     */
    record Point(int x) { }

    /** Doc. */
    class Built {
        /** Builds one. */
        Built() { }
    }
}
