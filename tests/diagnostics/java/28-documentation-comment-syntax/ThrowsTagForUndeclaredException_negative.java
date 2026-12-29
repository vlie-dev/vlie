//! tests: J28025 unchecked-or-declared-exception
//! expect: none
//! options: -Xdoclint:reference
//! verdict: javac 25.0.5 accept h=f4030f2daa9a16a2
import java.io.FileNotFoundException;
import java.io.IOException;

/** Holds. */
class Negative {
    /** Runs.
     * @throws IOException declared
     * @throws FileNotFoundException below a declared one
     * @throws IllegalStateException unchecked
     * @throws Error an error
     * @throws X the type variable
     */
    <X extends Exception> void run() throws IOException, X {}
}
