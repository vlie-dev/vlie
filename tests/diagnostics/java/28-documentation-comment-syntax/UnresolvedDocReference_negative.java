//! tests: J28023 reference-resolves
//! expect: none
//! options: -Xdoclint:reference
//! verdict: javac 25.0.5 accept h=4317e6b333ef0bfd
import java.util.ArrayList;
import java.util.List;
import java.util.Map;

/**
 * Holds {@link List}, {@link java.util}, {@link java.base}, {@link String[]}
 * and {@link java.base/java.lang.Object}. {@link #A}, {@link #g},
 * {@link #h(String[])}, {@link #h(String...)}, {@link #l(List)},
 * {@link #l(java.util.List<String>)}, {@link #m(long)}, {@link #m(int)},
 * {@link #m(Unknown)}, {@link #g(Number)}.
 * {@link Map.Entry#getKey()}, {@link List#add(Object)},
 * {@link ArrayList#hashCode()}, {@link ArrayList#isEmpty},
 * {@link ArrayList#ArrayList(int)}, {@link ArrayList#size()},
 * {@link Object#wait(long, int)}.
 * {@link E#values()}, {@link E#valueOf(String)}, {@link E#X},
 * {@link E#name()}, {@link R#x()}, {@link R#R(int)}, {@link Inner#Inner()},
 * {@link Inner#Inner}, {@link Inner#inherited()}, {@link Negative#A},
 * {@link T}, {@link T#toString}, {@link A}.
 *
 * @param <T> the t
 * @see "A book"
 * @see <a href="https://example.com">a page</a>
 * @see #g(Number)
 */
class Negative<T> extends Base {
    /** The a. */
    int A = 1;

    /** The base's: {@link #inherited()}, {@link #outer}. */
    static class Inner extends Base {
        /** The outer's: {@link #g}, {@link #A}. */
        int x;
    }

    /** E. */
    enum E {
        /** X. */
        X
    }

    /**
     * R.
     * @param x the x
     */
    record R(int x) {}

    /**
     * G.
     * @param n the n
     * @throws IllegalStateException never
     */
    void g(Number n) {}

    /** H. */
    void h(String... a) {}

    /** L. */
    void l(List<String> a) {}

    /** M. */
    void m(long a) {}

    /** Outer. */
    void outer() {}

    /** Anonymous. */
    Object o = new Base() {
        /** Its own: {@link #q}, {@link #inherited}, {@link #A}. */
        int q;
    };
}

/** Base. */
class Base {
    /** Inherited. */
    void inherited() {}
}
