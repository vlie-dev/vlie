//! verdict: javac 27.0.1.1 reject h=dd67714473c889ce compiler.err.var.might.already.be.assigned@5:53
class T {
    void finalInCatch() {
        final int x;
        try { x = 1; } catch (RuntimeException e) { x = 2; }
//                                                  ^^^^^ J21002 assigned-in-try-and-catch
    }
}
