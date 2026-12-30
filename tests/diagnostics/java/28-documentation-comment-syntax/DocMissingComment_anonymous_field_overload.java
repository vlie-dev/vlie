//! tests: J28019 anonymous-overload-same-arity
//! xlint: -Xdoclint
//! verdict: javac 27.0.1.1 accept h=d78f5d67c04051b2 compiler.warn.dc.default.constructor@22:34 compiler.warn.dc.missing.comment@27:21 compiler.warn.dc.missing.comment@38:25
/** Base. */
class Base {
    /** Creates base. */
    public Base() { }

    /**
     * One.
     * @param a value
     */
    public void m(int a) { }
}

/** Outer. */
class Outer {
    /** Creates outer. */
    public Outer() { }

    /** Anonymous field initializer. */
    final Base anon = new Base() {
    //~^ J28020 class-without-constructor
        @Override
        public void m(int a) { }

        public void m(String a) { }
        //~^ J28019 anonymous-overload-same-arity

        /** Nested member class inside anonymous body. */
        class Inner extends Base {
            /** Creates inner. */
            public Inner() { }

            @Override
            public void m(int a) { }

            public void m(String a) { }
            //~^ J28019 anonymous-overload-same-arity
        }
    };
}
