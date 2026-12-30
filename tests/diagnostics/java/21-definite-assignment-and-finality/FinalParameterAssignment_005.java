//! verdict: javac 27.0.1.1 reject h=6d74f6e2d97c2a15 compiler.err.final.parameter.may.not.be.assigned@7:13
// A single-type catch parameter declared `final` is a final parameter.
class T {
    void f() {
        try {
        } catch (final NullPointerException e) {
            e = null;
//          ^^^^^^^^ J21005 assign-final-catch-parameter
        }
    }
}
