//! tests: J10001 captured-argument
//! expect: none
//! verdict: javac 27.0.1.1 accept h=4ffeb73299446e0a
import java.util.concurrent.CompletionStage;

class Creations {
    interface Function<T, R> {
        R apply(T t) throws Throwable;
    }

    interface Source {}

    interface Publisher<T> {}

    static <T> Function<T, T> identity() {
        return null;
    }

    static class Switch<T> {
        Switch(Publisher<T> source, Function<? super T, ? extends Source> mapper, boolean delay) {}
    }

    static class FromStage<T> {
        FromStage(CompletionStage<T> stage) {}
    }

    static Object assemble(Object o) {
        return o;
    }

    Object nested(Publisher<? extends Source> sources) {
        return assemble(new Switch<>(sources, identity(), false));
    }

    Object returned(CompletionStage<?> stage) {
        return new FromStage<>(stage);
    }

    FromStage<?> assigned(CompletionStage<? extends Number> stage) {
        FromStage<? extends Number> created = new FromStage<>(stage);
        return created;
    }
}
