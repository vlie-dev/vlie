//! tests: J28029 throws-not-throwable
//! tests: J28029 throws-outside-method
//! options: -Xdoclint:reference
//! verdict: javac 27.0.1.1 reject h=032c46f8819ba0e0 compiler.err.dc.invalid.throws@7:4 compiler.err.dc.invalid.throws@11:8 compiler.err.dc.invalid.throws@16:8

/** Holds.
 * @throws RuntimeException a class throws nothing */
//~^ J28029 throws-outside-method
class DocThrowsInvalid<T> {
    /** Runs.
     * @throws String not a throwable */
    //~^ J28029 throws-not-throwable
    void run() {}

    /** Walks.
     * @throws T not a throwable */
    //~^ J28029 throws-not-throwable
    void walk() {}
}
