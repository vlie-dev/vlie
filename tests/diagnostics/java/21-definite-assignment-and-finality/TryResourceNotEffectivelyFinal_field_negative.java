//! expect: none
//! tests: J21010 final-field-resource
//! verdict: javac 27.0.1.1 accept h=113b50b354b5c8e9
class Holder {
    final AutoCloseable field = null;

    void open(Holder other) throws Exception {
        try (field; this.field; other.field; Constants.SHARED) {}
    }
}

interface Constants {
    AutoCloseable SHARED = null;
}

record Wrapper(AutoCloseable component) {
    void open() throws Exception {
        try (component; this.component) {}
    }
}
