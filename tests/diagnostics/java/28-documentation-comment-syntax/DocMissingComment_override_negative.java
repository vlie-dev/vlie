//! tests: J28019 overriding-method
//! expect: none
//! xlint: -Xdoclint
//! verdict: javac 27.0.1.1 accept h=38f87df724b9a26b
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
     * Tagged.
     * @param a value
     */
    public void tagged(int a) { }

    /**
     * Documented.
     * @param a value
     */
    public void documented(int a) { }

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

    public void m(int a) { }

    /**
     * @param a value
     */
    public void tagged(int a) { }

    /** Override. */
    public void documented(int a) { }

    public void apply(String value) { }

    public int compareTo(Sub other) { return 0; }

    public boolean equals(Object other) { return this == other; }
}
