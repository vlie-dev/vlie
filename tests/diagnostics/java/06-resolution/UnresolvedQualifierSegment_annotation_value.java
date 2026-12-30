//! tests: J06001 annotation-value-missing-package
//! verdict: javac 27.0.1.1 reject h=41c6dee1df0072b2 compiler.err.doesnt.exist@5:18 compiler.err.doesnt.exist@7:15 compiler.err.doesnt.exist@10:19
@interface Mark { int value(); }
class Values {
    @Mark(no.such.pkg.X) int f;
//        ^^^^^^^ J06001 annotation-value-missing-package
    @Mark(nope.Thing.X) int g;
//        ^^^^ J06001 annotation-value-missing-package
    void m() {
        @Mark(nope.Thing.X) int local = 0;
//            ^^^^ J06001 annotation-value-missing-package
    }
}
