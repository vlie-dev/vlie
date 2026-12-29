//! tests: J10002 numeric-conditional-is-one-lambda-result
//! expect: none
//! verdict: javac 27.0.1.1 accept h=d192eda5b79b1bc6
// A conditional whose operands are both numeric is a standalone expression of
// their promoted type (JLS 15.25.2), so a lambda body `b ? 0.0f : 1.0` is one
// `double` result, not a `Float` and a `Double` one.
import java.util.List;
import java.util.Map;
import java.util.function.Function;
import java.util.stream.Collectors;

class Weights {
    static double weight() {
        return 1;
    }

    static <V> Map<String, V> tabulate(Function<? super String, ? extends V> f) {
        return Map.of();
    }

    Map<String, Double> literalAndCall(List<String> names, boolean zero) {
        return names.stream()
            .collect(Collectors.toUnmodifiableMap(n -> n, n -> zero ? 0.0f : weight()));
    }

    Map<String, Double> twoLiterals(boolean zero) {
        return tabulate(n -> zero ? 0.0f : 1.0);
    }

    Map<String, Double> blockBody(boolean zero) {
        return tabulate(n -> {
            return zero ? 0 : weight();
        });
    }

    double withoutTarget(boolean zero) {
        var weights = tabulate(n -> zero ? 0.0f : 1.0);
        double first = weights.get("first");
        return first;
    }

    Map<String, Number> referenceConditional(boolean zero, Number other) {
        return tabulate(n -> zero ? 0.0f : other);
    }
}
