//! tests: J23009 field-access-of-any-qualifier
//! expect: none
//! verdict: javac 27.0.1.1 accept h=40ae9f4ab19146c8
// A resource that is a field access names a variable whatever it selects
// from (JLS 14.20.3), as javac's parser takes any selection: checkstyle's
// `try (new R() { }.wrapper.field)` and `try ((c ? v : w).wrapper.field)`.
class Resources implements AutoCloseable {
    static class Wrapper {
        final Resources field = null;
    }

    final Wrapper wrapper = new Wrapper();

    static Resources make() {
        return new Resources();
    }

    public void close() {}

    void run(boolean c) throws Exception {
        Resources v = new Resources();
        try (new Resources() { }.wrapper.field) {
        }
        try ((c ? v : new Resources()).wrapper.field) {
        }
        try (make().wrapper.field) {
        }
    }
}
