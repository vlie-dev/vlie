//! tests: J28028 return-on-no-value
//! varies: generic void methods with an annotation after type parameters
//! options: -Xdoclint:reference
//! verdict: javac 27.0.1.1 reject h=cbf51a0f47fc1e40 compiler.err.dc.invalid.return@7:9 compiler.err.dc.invalid.return@11:9
@interface Mark {}
interface DocReturnInvalid_annotated_void {
    /** @return Nothing. */ //~ J28028
    <T> @Mark void marked();
    /** @return Value. */
    <T> @Mark T typed();
    /** {@return Nothing.} */ //~ J28028
    <T> @Mark void inline();
}
