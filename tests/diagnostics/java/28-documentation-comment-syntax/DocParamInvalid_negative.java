//! tests: J28027 declaration-with-parameters
//! expect: none
//! options: -Xdoclint:reference
//! verdict: javac 27.0.1.1 accept h=4385cc3e8113f980

/** Holds.
 * @param <T> the t */
interface Negative<T> {
    /** R.
     * @param x the x */
    record R(int x) {}
}
