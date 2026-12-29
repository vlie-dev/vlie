//! tests: J08001 inner-class-result-of-a-method-reference
//! expect: none
//! verdict: javac 27.0.1.1 accept h=54fe98a902fc6072
import java.util.Collections;
import java.util.List;
import java.util.stream.Stream;

abstract class Builder<T, A> {
    List<String> names;

    void build() {
        List<Processed> processed = Collections.emptyList();
        processed = names.stream()
            .map(this::toProcessed)
            .flatMap(this::flatten)
            .map(this::addDefaults)
            .toList();
    }

    private Processed toProcessed(String name) {
        return null;
    }

    private Stream<Processed> flatten(Processed processed) {
        return null;
    }

    private Processed addDefaults(Processed processed) {
        return processed;
    }

    private final class Processed {
        private T type;
    }
}
