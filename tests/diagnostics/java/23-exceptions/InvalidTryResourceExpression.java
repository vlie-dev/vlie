//! verdict: javac 27.0.1.1 reject h=77c7efc72c4479d3 compiler.err.try.with.resources.expr.needs.var@4:14
class T {
    void m() throws Exception {
        try (new R()) {
//           ^^^^^^^ J23009 creation-resource
        }
    }
}
class R implements AutoCloseable {
    public void close() {}
}
