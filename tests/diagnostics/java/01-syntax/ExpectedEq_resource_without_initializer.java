//! verdict: javac 27.0.1.1 reject h=a660e1575556c681 compiler.err.expected@5:29 compiler.err.expected@7:29
// A resource that declares a variable has to initialize it.
class Resources {
    void open() throws Exception {
        try (AutoCloseable a) { //~ J01025 resource-without-initializer
        }
        try (AutoCloseable b; AutoCloseable c = null) { //~ J01025 resource-without-initializer
        }
    }
}
