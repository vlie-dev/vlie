//! tests: J11002 collect-after-unavailable-lambda-method
//! expect: none
//! verdict: javac 25.0.5 accept h=06851dfec85936a1
import java.util.List;
import java.util.stream.Collectors;

class FormattedCollect {
    String render(List<String> values) {
        return values.stream()
                .map(value -> "[%s]".formatted(value))
                .collect(Collectors.joining(", ", "[", "]"));
    }
}
