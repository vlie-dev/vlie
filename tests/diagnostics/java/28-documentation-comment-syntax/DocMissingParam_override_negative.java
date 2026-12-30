//! tests: J28022 overriding-method
//! expect: none
//! xlint: -Xdoclint
//! verdict: javac 27.0.1.1 accept h=1152d86cd8ecfb94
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

    /** Override. */
    public void m(int a) { }

    /** Override. */
    public void apply(String value) { }

    /**
     * Override.
     * @return comparison
     */
    public int compareTo(Sub other) { return 0; }
}
