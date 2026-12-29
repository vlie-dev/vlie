//! verdict: javac 27.0.1.1 reject h=47db7042cfe7450a compiler.err.unreported.exception.implicit.close@8:18 compiler.err.unreported.exception.implicit.close@8:37
class EachResource {
    static class Res implements AutoCloseable {
        public void close() throws Exception { }
    }

    void use() {
        try (Res a = new Res(); Res b = new Res()) {
//               ^ J23005 each-resource-at-its-variable
//                                  ^ J23005 each-resource-at-its-variable
        } catch (java.io.IOException e) {
        }
    }
}
