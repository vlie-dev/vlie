//! tests: J28022 documented-or-inherited-parameters
//! expect: none
//! xlint: -Xdoclint
//! verdict: javac 27.0.1.1 accept h=822ef202353fad50
/**
 * Checks.
 * @param <T> the type
 */
interface Checks<T> {
    /**
     * Doc.
     * @param <U> the u
     * @param x the x
     * @param y the y
     */
    <U> void run(int x, U y);

    /** Doc {@inheritDoc}. */
    void walk(int x);

    /**
     * A point.
     * @param x the x
     */
    record Point(int x) {
        /** Checks the point. */
        public Point { }
    }
}
