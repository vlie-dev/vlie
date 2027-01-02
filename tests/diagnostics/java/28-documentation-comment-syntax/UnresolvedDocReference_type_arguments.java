//! tests: J28023 wrong-type-arguments
//! options: -Xdoclint:reference
//! verdict: javac 27.0.1.1 reject h=bebc2d9015ab09f4 compiler.err.dc.ref.not.found@6:16 compiler.err.dc.ref.not.found@6:39 compiler.err.dc.ref.not.found@11:16 compiler.err.dc.ref.not.found@11:55 compiler.err.dc.ref.not.found@16:16
/** Holds. */
class UnresolvedDocReferenceTypeArguments {
    /** {@link Two<String>.In} {@link Two<Missing,Integer>.In} */
    //~^ J28023 wrong-type-arguments
    //~^^ J28023 wrong-type-arguments
    int qualifier;

    /** {@link Two<String,Integer>.In<String>} {@link String<Integer>} */
    //~^ J28023 wrong-type-arguments
    //~^^ J28023 wrong-type-arguments
    int own;

    /** {@link Two<String>#in} */
    //~^ J28023 wrong-type-arguments
    int member;

    static class Two<X, Y> {
        int in;

        class In {}
    }
}
