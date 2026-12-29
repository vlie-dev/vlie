//! tests: J10002 not-null-array-element-of-an-exact-reference
//! expect: none
//! verdict: javac 27.0.1.1 accept h=85e0cd7d3f17cfab
import java.util.Optional;

interface Filter {}

class Filters {
    Filter include(String... patterns) {
        return null;
    }

    Filter exclude(String[] patterns) {
        return null;
    }

    void apply(Filter... filters) {}

    void run(Optional<String[]> patterns) {
        patterns.map(this::include).ifPresent(f -> apply(f));
        patterns.map(this::exclude).ifPresent(f -> apply(f));
    }
}
