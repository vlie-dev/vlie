//! tests: J28023 inner-class-in-static-declaration
//! options: -Xdoclint:reference
//! verdict: javac 27.0.1.1 reject h=d758445804df9f6a compiler.err.dc.ref.not.found@6:16 compiler.err.dc.ref.not.found@6:30 compiler.err.dc.ref.not.found@11:16 compiler.err.dc.ref.not.found@15:16 compiler.err.dc.ref.not.found@18:20
/** Holds. */
class UnresolvedDocReferenceStaticInnerClass<T> {
    /** {@link Inner} {@link Inner#field} */
    //~^ J28023 inner-class-in-static-declaration
    //~^^ J28023 inner-class-in-static-declaration
    static int field;

    /** {@link Inner} */
    //~^ J28023 inner-class-in-static-declaration
    static void method() {}

    /** {@link Inner} */
    //~^ J28023 inner-class-in-static-declaration
    static class Nested {
        /** {@link Inner.Deep} */
        //~^ J28023 inner-class-in-static-declaration
        int field;
    }

    class Inner {
        int field;

        class Deep {}
    }
}
