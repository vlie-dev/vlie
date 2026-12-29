//! tests: J10003 f-bounded-capture-bounds-itself
//! expect: none
//! verdict: javac 27.0.1.1 accept h=7a682ec6aecedee3
// Capturing `Self<T, ?>` for `<T, S extends Self<T, S>>` bounds the capture
// `CAP` by `Self<T, CAP>`, itself in its own bound (JLS 5.1.10), so `S = CAP`
// meets `S extends Self<T, S>` and a diamond over the same parameters infers,
// as guava's `new GeneralSpliteratorOfPrimitive<>(split, consumerizer)` with
// a `Spliterator.OfPrimitive<E, C, ?>` does.
import java.util.Spliterator;
import java.util.function.Consumer;
import java.util.function.Function;

interface Self<T, S extends Self<T, S>> {}

class Probe {
    static <T, S extends Self<T, S>> void take(Self<T, S> self) {}

    static final class Box<T, S extends Self<T, S>> {
        Box(Self<T, S> self) {}
    }

    static final class Prim<E, C, S extends Spliterator.OfPrimitive<E, C, S>> {
        Prim(Spliterator.OfPrimitive<E, C, S> spliterator, Function<Consumer<? super E>, C> consumerizer) {}
    }

    static <T> void use(Self<T, ?> any, Self<String, ?> fixed) {
        take(any);
        take(fixed);
        new Box<>(any);
        new Box<>(fixed);
    }

    static <E, C> Object wrap(Spliterator.OfPrimitive<E, C, ?> split, Function<Consumer<? super E>, C> consumerizer) {
        return split == null ? null : new Prim<>(split, consumerizer);
    }
}
