//! tests: J04001 qualified-field-hidden-through-subclass
//! verdict: javac 27.0.1.1 reject h=98b40d7c22da9dac compiler.err.report.access@16:23
// `B`'s private `x` hides `A`'s public one on the only path from `C`, so
// `new C().x` is javac's access error on `B.x`, never `A.x`
// (`Resolve.findField` stops at the first superclass declaring it).
class A {
    public int x;
}
class B extends A {
    @SuppressWarnings("unused")
    private int x;
}
class C extends B {}
class Use {
    int read() {
        return new C().x;
        //     ^^^^^^^^^ J04001 qualified-field-hidden-through-subclass
    }
}
