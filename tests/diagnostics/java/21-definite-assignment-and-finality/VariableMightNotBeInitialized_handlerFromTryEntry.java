//! verdict: javac 27.0.1.1 reject h=89f7a04335ff8de3 compiler.err.var.might.not.have.been.initialized@5:61 compiler.err.var.might.not.have.been.initialized@11:42
class T {
    void readInCatch() {
        int x;
        try { x = 1; } catch (RuntimeException e) { int y = x; }
//                                                          ^ J21001 read-in-catch-after-try
    }

    void readInFinally() {
        int x;
        try { x = 1; } finally { int y = x; }
//                                       ^ J21001 read-in-finally-after-try
    }
}
