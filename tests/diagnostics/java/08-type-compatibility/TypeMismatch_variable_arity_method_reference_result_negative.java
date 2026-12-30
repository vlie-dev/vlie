//! tests: J08001 variable-arity-method-reference-result
//! expect: none
//! verdict: javac 27.0.1.1 accept h=6538350669719734
import java.util.stream.Stream;

// spring's `InstantFormatterTests`: `provideArguments().map(Arguments::of)`
// with no target, where junit's `Arguments.of(Object...)` is reached in the
// variable-arity phase, so `map`'s `R` takes its result `Arguments`, and a
// fixed-arity call through the same reference keeps the array.
interface Arguments {
    static Arguments of(Object... arguments) {
        return null;
    }
}

class Provider {
    Stream<Arguments> provide() {
        return provideArguments().map(Arguments::of).limit(10);
    }

    Stream<Arguments> strings(Stream<String> names) {
        return names.map(Arguments::of).limit(10);
    }

    Stream<Arguments> arrays(Stream<Object[]> rows) {
        return rows.map(Arguments::of).limit(10);
    }

    Stream<?> provideArguments() {
        return null;
    }
}
