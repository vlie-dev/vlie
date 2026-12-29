//! tests: J23001 expression-resource-close-handled
//! expect: none
//! verdict: javac 27.0.1.1 accept h=99394ffa8c5290fc
class ExpressionResourceHandled {
    static class Res implements AutoCloseable {
        public void close() throws Exception { }
    }

    static class Quiet implements AutoCloseable {
        public void close() { }
    }

    void caught() {
        Res r = new Res();
        try (r) {
        } catch (Exception e) {
        }
    }

    void declared() throws Exception {
        Res r = new Res();
        try (r) {
        }
    }

    void unchecked() {
        Quiet q = new Quiet();
        try (q) {
        }
    }
}
