//! tests: J28019 overload-same-arity
//! xlint: -Xdoclint
//! verdict: javac 27.0.1.1 accept h=366fd7b699084a62 compiler.warn.dc.missing.comment@11:21
/** Modes. */
enum Mode {
    /** Fast mode. */
    FAST {
        @Override
        public void run(int a) { }

        public void run(String a) { }
        //~^ J28019 overload-same-arity
    };

    /**
     * Runs with an int.
     * @param a count
     */
    public void run(int a) { }
}
