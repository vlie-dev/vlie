//! tests: J28021 overload-same-arity
//! xlint: -Xdoclint
//! verdict: javac 25.0.5 accept h=6e6fa21269f7a6f4 compiler.warn.dc.empty.main.description@22:8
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

    /**
     * @param a the string
     */
    //~^^ J28021 overload-same-arity
    public void m(String a) { }
}
