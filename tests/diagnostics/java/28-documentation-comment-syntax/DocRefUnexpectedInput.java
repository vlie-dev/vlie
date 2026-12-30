//! tests: J28015 text-after-member-name
//! tests: J28015 member-in-type-only-reference
//! tests: J28015 text-after-type
//! xlint: -Xdoclint
//! verdict: javac 27.0.1.1 reject h=384b46cce0811c45 compiler.err.dc.ref.unexpected.input@9:27 compiler.err.dc.ref.unexpected.input@14:32 compiler.err.dc.ref.unexpected.input@19:27
/** Checks. */
interface Checks {
    /** Doc.
     * @see String#isEmpty% */
    //~^ J28015 text-after-member-name
    int A = 1;

    /** Doc.
     * @throws RuntimeException#run when */
    //~^ J28015 member-in-type-only-reference
    void run();

    /** Doc.
     * @see Checks<Object>> */
    //~^ J28015 text-after-type
    int B = 2;
}
