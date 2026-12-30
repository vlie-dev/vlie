//! tests: J28019 unknown-supertype-or-signature
//! xlint: -Xdoclint
//! verdict: javac 27.0.1.1 reject h=e7d6bfbe05f057e2 compiler.err.cant.resolve(-,kindname.class)@5:19 compiler.warn.dc.missing.comment@10:17 compiler.err.cant.resolve.location(compiler.misc.location,kindname.class)@22:19
/** Sub with unresolved supertype. */
class Sub extends MissingBase {
               // ^^^^^^^^^^^ J06007
    /** Creates sub. */
    public Sub() { }

    public void m(String a) { }
}

/** Base with unresolved parameter type. */
class Base {
    /** Creates base. */
    public Base() { }

    /**
     * One.
     * @param a value
     */
    public void n(MissingParam a) { }
               // ^^^^^^^^^^^^ J06007
}

/** Sub with unresolved supertype method signature. */
class SubSig extends Base {
    /** Creates sub. */
    public SubSig() { }

    public void n(String a) { }
}
