//! tests: J28004 param-name-missing
//! xlint: -Xdoclint
//! verdict: javac 27.0.1.1 reject h=25dd6613e58267fa compiler.err.dc.identifier.expected@8:17 compiler.err.dc.identifier.expected@14:16
/** Checks. */
interface Checks {
    /**
     * Doc.
     * @param 123 */
    //~^ J28004 param-name-missing
    void run();

    /**
     * Doc.
     * @param <> */
    //~^ J28004 param-name-missing
    void stop();
}
