//! tests: J28028 return-on-no-value
//! options: -Xdoclint:reference
//! verdict: javac 27.0.1.1 reject h=984648f47e58897b compiler.err.dc.invalid.return@6:4 compiler.err.dc.invalid.return@10:8 compiler.err.dc.invalid.return@14:17

/** Holds.
 * @return a class returns nothing */
//~^ J28028 return-on-no-value
class DocReturnInvalid {
    /** Runs.
     * @return nothing */
    //~^ J28028 return-on-no-value
    void run() {}

    /** Builds: {@return nothing} */
    //~^ J28028 return-on-no-value
    DocReturnInvalid() {}
}
