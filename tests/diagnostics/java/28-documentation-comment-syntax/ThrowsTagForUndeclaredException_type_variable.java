//! tests: J28025 type-variable-chain-not-declared
//! options: -Xdoclint:reference
//! verdict: javac 27.0.1.1 reject h=e6c001f8c592dc10 compiler.err.dc.exception.not.thrown@8:16

/** Holds. */
class ThrowsTagForUndeclaredExceptionTypeVariable {
    /** F.
     * @throws T never */
    //~^ J28025 type-variable-chain-not-declared
    <T extends U, U extends Exception> void f() {}
}
