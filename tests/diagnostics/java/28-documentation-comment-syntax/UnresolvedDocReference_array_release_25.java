//! tests: J28023 array-type-before-javac-27
//! release: 25
//! options: -Xdoclint:reference
//! verdict: javac 25.0.5 reject h=046de3a46361efa1 compiler.err.dc.ref.not.found@7:37
/**
 * {@link String[]}, {@link java.lang.String[]}, {@link T[]},
 * {@link Names[]#count} and {@link java.base/java.lang.String[]}.
 *
 * @param <T> the t
 */
//~^^^^ J28023 array-type-before-javac-27
class Names<T> {
    /** The count. */
    int count;
}
