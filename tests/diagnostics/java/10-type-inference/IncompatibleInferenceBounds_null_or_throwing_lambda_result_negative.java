//! tests: J10002 lambda-returning-null-or-only-throwing-bounds-nothing
//! expect: none
//! verdict: javac 25.0.5 accept h=2b473bf35f868474
import java.util.function.Supplier;

class Box<T> {
    static <T> Box<T> of(Supplier<? extends T> supplier) { return new Box<>(); }

    Box<T> touch() { return this; }

    static void use() {
        Box<Object> thrown = Box.of(() -> { throw new IllegalStateException(); }).touch();
        Box<Object> empty = Box.of(() -> null).touch();
        Box<String> named = Box.of(() -> null);
    }
}
