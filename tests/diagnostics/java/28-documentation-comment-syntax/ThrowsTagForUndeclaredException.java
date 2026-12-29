//! tests: J28025 checked-exception-not-declared
//! options: -Xdoclint:reference
//! verdict: javac 27.0.1.1 reject h=548a2e8da1614d41 compiler.err.dc.exception.not.thrown@9:16 compiler.err.dc.exception.not.thrown@14:16 compiler.err.dc.exception.not.thrown@19:19
import java.io.IOException;

/** Holds. */
class ThrowsTagForUndeclaredException {
    /** Runs.
     * @throws IOException never */
    //~^ J28025 checked-exception-not-declared
    void run() {}

    /** Walks.
     * @throws Throwable wider than the clause */
    //~^ J28025 checked-exception-not-declared
    void walk() throws IOException {}

    /** Builds.
     * @exception Exception never */
    //~^ J28025 checked-exception-not-declared
    ThrowsTagForUndeclaredException() {}
}
