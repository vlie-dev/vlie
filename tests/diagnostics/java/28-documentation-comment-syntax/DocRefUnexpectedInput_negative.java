//! tests: J28015 well-formed-references
//! tests: J28014 well-formed-parameter-types
//! tests: J28013 parameter-list-ends-reference
//! expect: none
//! xlint: -Xdoclint
//! verdict: javac 27.0.1.1 accept h=35b049bbf4377d61
import java.util.List;

/** Checks. */
interface Checks {
    /** Doc {@link List#add(int, Object)}, {@link #run(int...)} and {@link java.base/java.util.Map}.
     * @see #run(int[])
     * @see Checks#run(int[] x) the run
     * @see List
     */
    int A = 1;

    /** Doc.
     * @param x the x */
    void run(int... x);
}
