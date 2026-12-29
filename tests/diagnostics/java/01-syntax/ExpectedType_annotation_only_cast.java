//! tests: J01007 annotation-only-cast
//! verdict: javac 25.0.5 reject h=7bfdd2be5d2a9dc4 compiler.err.illegal.start.of.type@5:32
class C {
    void m() {
        Object o = (@Deprecated) "";
//~^ J01007
    }
}
