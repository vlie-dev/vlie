//! tests: J10002 target-bounds-contradict-the-arguments
//! verdict: javac 27.0.1.1 reject h=d7be1b785049cd6c compiler.err.prob.found.req(compiler.misc.incompatible.bounds,-)@40:32
// Check-phase attribution of an inexact method reference against a void or
// concrete-return functional interface (`System.out::println` against
// `Consumer<Integer>`, `Builder::setDim` against `BiConsumer<Builder, Integer>`,
// `Objects::toString` against `Function<Integer, String>`) must record the
// attributed target rather than leaving Error in the invocation's argument
// pairs, so valid calls type-check cleanly and real target contradictions
// still fire J10002 (JLS 18.5.2.2).
import java.util.Objects;
import java.util.function.BiConsumer;
import java.util.function.Consumer;
import java.util.function.Function;
import java.util.function.Supplier;

class CheckPhaseMethodRef {
    static class Builder {
        void setDim(int x) {}

        void setDim(int x, int y) {}
    }

    static <T> void configure(T value, Consumer<T> c, Function<T, String> f) {}

    static <T> T declare(Supplier<T> ctor, BiConsumer<T, Integer> setter, int n) {
        T t = ctor.get();
        setter.accept(t, n);
        return t;
    }

    static <T, R> R applyBoth(T x, Function<T, R> f, Consumer<T> c) {
        c.accept(x);
        return f.apply(x);
    }

    void use() {
        configure(42, System.out::println, Objects::toString);
        Builder b = declare(Builder::new, Builder::setDim, 42);
        String ok = applyBoth(42, Objects::toString, System.out::println);
        Integer bad = applyBoth(42, Objects::toString, System.out::println);
//                    ^ J10002 target-bounds-contradict-the-arguments
    }
}
