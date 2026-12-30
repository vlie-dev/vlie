//! tests: J28021 overriding-method
//! expect: none
//! xlint: -Xdoclint
//! verdict: javac 27.0.1.1 accept h=1f3db35ebbb452de
/**
 * Base.
 * @param <T> element type
 */
class GenericBase<T> {
    /** Creates base. */
    public GenericBase() { }

    /**
     * Plain.
     * @param a value
     */
    public void m(int a) { }

    /**
     * Applies.
     * @param value item
     */
    public void apply(T value) { }
}

/** Sub. */
class Sub extends GenericBase<String> implements Comparable<Sub> {
    /** Creates sub. */
    public Sub() { }

    /**
     * @param a value
     */
    public void m(int a) { }

    /**
     * @param value item
     */
    public void apply(String value) { }

    /**
     * @param other other
     * @return comparison
     */
    public int compareTo(Sub other) { return 0; }
}
