//! verdict: javac 27.0.1.1 reject h=28def4a5b60d0a13 compiler.err.try.with.resources.expr.effectively.final.var@5:14
class T {
    void m() {
        R ac = new R();
        try (ac) {
//           ^^ J21010 reassigned-resource-variable
            ac = null;
        }
    }
}
class R implements AutoCloseable {
    @Override
    public void close() {
    }
}
