//! tests: J28023 type-variable-in-static-declaration
//! options: -Xdoclint:reference
//! verdict: javac 27.0.1.1 reject h=ba46711b191e3e33 compiler.err.dc.ref.not.found@6:16 compiler.err.dc.ref.not.found@10:16 compiler.err.dc.ref.not.found@14:16 compiler.err.dc.ref.not.found@17:20 compiler.err.dc.ref.not.found@22:16
/** Holds. */
class UnresolvedDocReferenceStatic<T> {
    /** {@link T} */
    //~^ J28023 type-variable-in-static-declaration
    static int field;

    /** {@link T} {@link M} */
    //~^ J28023 type-variable-in-static-declaration
    static <M> void method() {}

    /** {@link T} */
    //~^ J28023 type-variable-in-static-declaration
    static class Nested {
        /** {@link T} */
        //~^ J28023 type-variable-in-static-declaration
        int field;
    }

    /** {@link T} */
    //~^ J28023 type-variable-in-static-declaration
    interface Face {}
}
