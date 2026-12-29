//! tests: J28024 parameter-documented
//! expect: none
//! options: -Xdoclint:reference
//! verdict: javac 27.0.1.1 accept h=97a152b72fd694a2

/** Holds.
 * @param <T> the t */
class Negative<T> {
    /** Runs.
     * @param <U> the u
     * @param x the x */
    <U> void run(U x) {}

    /** R.
     * @param x the x */
    record R(int x) {
        /** Checks.
         * @param x the x */
        R {}
    }
}
