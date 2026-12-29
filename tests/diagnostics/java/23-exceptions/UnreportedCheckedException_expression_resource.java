//! verdict: javac 27.0.1.1 reject h=31656005bd4e0b06 compiler.err.unreported.exception.need.to.catch.or.throw@9:14
class ExpressionResource {
    static class Res implements AutoCloseable {
        public void close() throws Exception { }
    }

    void use() {
        Res r = new Res();
        try (r) {
//           ^ J23001 expression-resource-close-throws
        }
    }
}
