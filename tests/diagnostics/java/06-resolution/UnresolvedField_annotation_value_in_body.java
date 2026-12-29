//! tests: J06006 annotation-value-in-body-missing-member
//! verdict: javac 27.0.1.1 reject h=325590ecd2f8a368 compiler.err.cant.resolve.location(compiler.misc.location,kindname.variable)@6:19
@interface Mark { int value(); }
class Body {
    void m() {
        @Mark(Body.NOPE) int d = 0;
//                 ^^^^ J06006 annotation-value-in-body-missing-member
    }
}
