//! verdict: javac 27.0.1.1 reject h=06b1c0ce4dcaa1e4 compiler.err.var.might.already.be.assigned@6:43 compiler.err.var.might.already.be.assigned@13:23
class T {
    boolean c() { return true; }

    void loopLocalTwice() {
        while (c()) { final int y; y = 1; y = 2; }
//                                        ^^^^^ J21002 loop-local-assigned-twice
    }

    void possiblyAssignedBeforeLoop() {
        final int x;
        if (c()) x = 1;
        while (c()) { x = 2; }
//                    ^^^^^ J21002 possibly-assigned-before-loop
    }
}
