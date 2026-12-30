//! expect: none
//! tests: J01025 resource-without-initializer
//! verdict: javac 27.0.1.1 accept h=1b2c068a14472e08
class Resources {
    final AutoCloseable field = null;

    void open(AutoCloseable a) throws Exception {
        try (a; this.field; AutoCloseable b = a) {
        }
    }
}
