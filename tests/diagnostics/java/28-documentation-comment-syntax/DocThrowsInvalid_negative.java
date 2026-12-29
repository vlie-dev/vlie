//! tests: J28029 throws-throwable
//! expect: none
//! options: -Xdoclint:reference
//! verdict: javac 25.0.5 accept h=e0a3d11ba63eacae

/** Holds. */
class Negative {
    /** Runs.
     * @throws Failure always */
    void run() throws Failure {}

    /** Failure. */
    static class Failure extends Exception {}
}
