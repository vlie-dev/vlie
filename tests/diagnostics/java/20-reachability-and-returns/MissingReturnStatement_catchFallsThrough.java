//! verdict: javac 27.0.1.1 reject h=14673cb790605b05 compiler.err.missing.ret.stmt@5:5
class T {
    int catchFallsThrough() {
        try { return 1; } catch (RuntimeException e) { }
    }
//  ^ J20003 catch-completes-normally
}
