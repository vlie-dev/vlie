//! tests: J11003 bound-reference-substitutes-the-receiver
//! expect: none
//! verdict: javac 27.0.1.1 accept h=80b18de43c82532d
import java.util.concurrent.atomic.AtomicReference;
import java.util.function.Consumer;
import java.util.function.Function;
import java.util.function.Supplier;

interface Streamable<T> {
    static Streamable<Integer> range(int start, int count) {
        return null;
    }

    static <T, R> Streamable<T> using(
            Supplier<? extends R> resource,
            Function<? super R, ? extends Streamable<? extends T>> body,
            Consumer<? super R> release) {
        return null;
    }
}

class BoundReference {
    void use() {
        var holder = new AtomicReference<Integer>(3);
        Streamable.using(() -> null, v -> Streamable.range(v != null ? v : 0, 5), holder::set);
        AtomicReference<Integer> typed = new AtomicReference<>(4);
        Streamable.using(() -> null, v -> Streamable.range(v != null ? v : 0, 5), typed::set);
    }
}
