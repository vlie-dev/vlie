//! tests: J28023 constructor-of-several-bounds
//! options: -Xdoclint:reference
//! verdict: javac 27.0.1.1 reject h=a9a78979f4d8fe7e compiler.err.dc.ref.not.found@6:16 compiler.err.dc.ref.not.found@6:36 compiler.err.dc.ref.not.found@6:51
/** Holds. */
class UnresolvedDocReferenceBounds {
    /** {@link T#Base(int)} {@link T#Base} {@link T#Runnable} */
    //~^ J28023 constructor-of-several-bounds
    //~^^ J28023 constructor-of-several-bounds
    //~^^^ J28023 constructor-of-several-bounds
    <T extends Base & Runnable> void f() {}

    static class Base {
        Base(int a) {}
    }
}
