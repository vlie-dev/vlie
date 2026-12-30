//! tests: J28019 overload-same-arity
//! xlint: -Xdoclint
//! verdict: javac 27.0.1.1 accept h=1709c2c90e0f4560 compiler.warn.dc.missing.comment@21:17 compiler.warn.dc.missing.comment@24:20
/** Base. */
class Base {
    /** Creates base. */
    public Base() { }

    /**
     * One.
     * @param a a
     */
    public void m(int a) { }
}

/** Sub. */
class Sub extends Base {
    /** Creates sub. */
    public Sub() { }

    public void m(String a) { }
    //~^ J28019 overload-same-arity

    public boolean equals(String other) { return false; }
    //~^ J28019 overload-same-arity
}
