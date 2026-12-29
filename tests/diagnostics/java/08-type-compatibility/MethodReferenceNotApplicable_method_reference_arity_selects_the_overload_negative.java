//! tests: J08010 method-reference-arity-selects-the-overload
//! expect: none
//! verdict: javac 27.0.1.1 accept h=3de4428d0018bf6c
import java.util.function.BiFunction;
import java.util.function.Function;

class Parser<T> {
    Parser(Class<T> type, BiFunction<String, Integer, T> function) {}

    Parser(Class<T> type, Function<String, T> function) {}

    static class Bar {
        static Bar of(String value) { return new Bar(); }
    }

    static Parser<Bar> make() {
        return new Parser<>(Bar.class, Bar::of);
    }
}
