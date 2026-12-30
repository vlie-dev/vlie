//! tests: J28023 anonymous-class-member-resolves
//! expect: none
//! options: -Xdoclint:reference
//! verdict: javac 27.0.1.1 accept h=fc3fb5e16a7a23ad

/** Holds. */
class Negative {
    Object o = new Runnable() {
        public void run() {}

        void take(int a) {}

        <T extends Number> void number(T t) {}

        void many(int... values) {}

        /** {@link #take(int)} {@link #take} {@link #q} {@link #run()}
         * {@link #hashCode()} {@link #number(Number)} {@link #many(int[])}
         * {@link #outer} */
        int q;
    };

    /** Outer. */
    void outer() {}
}
