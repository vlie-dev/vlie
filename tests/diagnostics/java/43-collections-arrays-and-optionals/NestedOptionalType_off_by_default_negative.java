//! tests: J43004 off-by-default
//! expect: none
//! verdict: javac 25.0.5 accept h=883d46fae838bbe8
import java.util.Optional;

class NestedOptionalType {
    Optional<Optional<String>> field;

    Optional<Optional<Integer>> method() {
        return Optional.empty();
    }
}
