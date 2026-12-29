//! verdict: javac 27.0.1.1 reject h=57fd3dfabea87763 compiler.err.try.with.resources.expr.needs.var@5:18
class T {
    R open() { return new R(); }
    void m() {
        try (open()) {
//           ^^^^^^ J23009 call-resource
        }
    }
}
class R implements AutoCloseable {
    public void close() {}
}
