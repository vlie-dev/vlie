//! tests: J23009 field-access-resource
//! expect: none
//! verdict: javac 25.0.5 accept h=87c4e3592f570a6e
class T {
    final R f = new R();
    static final R G = new R();
    void m() {
        try (this.f; T.G) {
        }
    }
}
class R implements AutoCloseable {
    public void close() {}
}
