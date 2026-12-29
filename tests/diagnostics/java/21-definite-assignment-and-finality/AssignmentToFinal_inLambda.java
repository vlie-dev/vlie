//! verdict: javac 27.0.1.1 reject h=6b91088c643255af compiler.err.cant.assign.val.to.var@5:30
class Q {
    void initialized() {
        final int x = 1;
        Runnable r = () -> { x = 2; };
//                           ^^^^^ J21006 initialized-final-assigned-in-lambda
    }
}
