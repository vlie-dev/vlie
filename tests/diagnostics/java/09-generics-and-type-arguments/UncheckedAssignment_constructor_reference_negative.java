//! tests: J09011 constructor-reference-result
//! expect: none
//! xlint: unchecked
//! verdict: javac 27.0.1.1 accept h=4eed9631a0eeab52
import static java.util.stream.Collectors.toMap;

import java.util.List;
import java.util.Map;
import java.util.NavigableMap;
import java.util.TreeMap;
import java.util.function.Supplier;

// Condition: a constructor reference to a generic class infers the class's
// arguments, so a collector built from `TreeMap::new` gives no raw result,
// returned directly or through a generic call's lambda.
class Collect {
    private static <T> T orElse(List<String> errors, Supplier<T> ok) {
        return ok.get();
    }

    static NavigableMap<Integer, String> direct(NavigableMap<Integer, List<String>> idx) {
        return idx.entrySet().stream()
                .collect(toMap(Map.Entry::getKey, e -> e.getValue().get(0), (d, x) -> d, TreeMap::new));
    }

    static NavigableMap<Integer, String> nested(
            NavigableMap<Integer, List<String>> idx, List<String> errors) {
        return orElse(errors, () -> idx.entrySet().stream()
                .collect(toMap(Map.Entry::getKey, e -> e.getValue().get(0), (d, x) -> d, TreeMap::new)));
    }
}
