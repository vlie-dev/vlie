//! tests: J28022 overload-same-arity
//! xlint: -Xdoclint
//! verdict: javac 27.0.1.1 accept h=09936e0d8488518f compiler.warn.dc.missing.param@22:17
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

    /** Overload. */
    public void m(String a) { }
    //~^ J28022 overload-same-arity
}
