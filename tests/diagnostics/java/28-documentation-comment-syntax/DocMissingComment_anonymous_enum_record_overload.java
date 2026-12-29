//! tests: J28019 anonymous-nested-enum-record-overload
//! xlint: -Xdoclint
//! verdict: javac 27.0.1.1 accept h=42e8541063ddb41b compiler.warn.dc.default.constructor@19:34 compiler.warn.dc.missing.comment@32:25 compiler.warn.dc.missing.comment@35:28 compiler.warn.dc.missing.comment@47:25 compiler.warn.dc.missing.comment@50:28
/** Base interface. */
interface Base {
    /**
     * One.
     * @param a value
     */
    void m(int a);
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

        /** Nested enum inside anonymous body. */
        enum E implements Base {
            /** Only constant. */
            A;

            @Override
            public void m(int a) { }

            public void m(String a) { }
            //~^ J28019 anonymous-nested-enum-record-overload

            public boolean equals(String o) { return false; }
            //~^ J28019 anonymous-nested-enum-record-overload
        }

        /**
         * Nested record with implicit accessor inside anonymous body.
         * @param x value
         */
        record R(int x) implements Base {
            @Override
            public void m(int a) { }

            public void m(String a) { }
            //~^ J28019 anonymous-nested-enum-record-overload

            public boolean equals(String o) { return false; }
            //~^ J28019 anonymous-nested-enum-record-overload
        }
    };
}
