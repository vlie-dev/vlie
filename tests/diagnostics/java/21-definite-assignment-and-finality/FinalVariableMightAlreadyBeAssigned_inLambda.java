//! verdict: javac 27.0.1.1 reject h=2ece1828d64e48f4 compiler.err.var.might.already.be.assigned@5:30
class Q {
    void blank() {
        final int y;
        Runnable r = () -> { y = 2; };
//                           ^^^^^ J21002 blank-final-assigned-in-lambda
    }
}
