//! tests: J28025 type-variable-bound-identity
//! options: -Xdoclint:reference
//! verdict: javac 27.0.1.1 reject h=63cbdf17542dafe7 compiler.err.dc.exception.not.thrown@19:16 compiler.err.dc.exception.not.thrown@29:16
/** Class with checked exception parameters.
 * @param <T> exception
 * @param <U> bound
 * @param <X> unrelated exception
 */
class A<T extends U,U extends Exception,X extends Exception> {
    /** Constructor. */
    A() {}
    /** Same.
     * @throws T Why
     */ void same() throws T {}
    /** Bound.
     * @throws T Why
     */ void bound() throws U {}
    /** Other.
     * @throws T Why */
    //~^ J28025 type-variable-bound-identity
    void other() throws X {}
    /** Method.
     * @param <V> exception
     * @param <W> bound
     * @throws V Why
     */ <V extends W,W extends Exception> void methodBound() throws W {}
    /** Shadowed.
     * @param <U> unrelated method parameter
     * @throws T Why */
    //~^ J28025 type-variable-bound-identity
    <U extends Exception> void shadowed() throws U {}
}
