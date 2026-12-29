//! tests: J28023 array-type
//! options: -Xdoclint:reference
//! verdict: javac 27.0.1.1 reject h=57710ff025b7972b compiler.err.dc.ref.not.found@5:11 compiler.err.dc.ref.not.found@5:29 compiler.err.dc.ref.not.found@5:57 compiler.err.dc.ref.not.found@5:72 compiler.err.dc.ref.not.found@6:11 compiler.err.dc.ref.not.found@6:34
/**
 * {@link String[]}, {@link java.lang.String[]}, {@link int[]}, {@link T[]},
 * {@link Names[]#count}, {@link java.base/java.lang.String[]} and
 * {@link #join(String[])}.
 *
 * @param <T> the t
 */
//~^^^^^^ J28023 array-type
//~^^^^^^^ J28023 array-type
//~^^^^^^^^ J28023 array-type
//~^^^^^^^^^ J28023 array-type
//~^^^^^^^^^ J28023 array-type
//~^^^^^^^^^^ J28023 array-type
class Names<T> {
    /** The count. */
    int count;

    /**
     * Joins.
     *
     * @param names the names
     */
    void join(String[] names) {}
}
