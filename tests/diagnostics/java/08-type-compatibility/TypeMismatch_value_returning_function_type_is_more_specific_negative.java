//! tests: J08001 value-returning-function-type-is-more-specific-than-void
//! expect: none
//! verdict: javac 27.0.1.1 accept h=f977ddf31510b66e
class Timeouts {
    interface Executable { void execute() throws Throwable; }

    interface ThrowingSupplier<T> { T get() throws Throwable; }

    static void within(long millis, Executable executable) {}

    static <T> T within(long millis, ThrowingSupplier<T> supplier) { return null; }

    static <T extends Throwable> T expect(Class<T> type, Executable executable) { return null; }

    static void use() {
        IllegalStateException e = within(10, () -> expect(IllegalStateException.class, () -> {}));
    }
}
