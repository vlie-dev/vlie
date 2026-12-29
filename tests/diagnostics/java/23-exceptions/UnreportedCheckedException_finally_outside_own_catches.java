//! verdict: javac 27.0.1.1 reject h=737d6b09bd3dce86 compiler.err.unreported.exception.need.to.catch.or.throw@7:13 compiler.err.unreported.exception.need.to.catch.or.throw@20:13
class FinallyOutsideOwnCatches {
    void plain() {
        try {
        } catch (RuntimeException e) {
        } finally {
            throw new Exception();
//          ^ J23001 finally-outside-own-catches
        }
    }

    static class Res implements AutoCloseable {
        public void close() { }
    }

    void withResource() {
        try (Res r = new Res()) {
        } catch (Exception e) {
        } finally {
            throw new Exception();
//          ^ J23001 finally-outside-own-catches
        }
    }
}
