//! tests: J43004 off-by-default
//! expect: none
//! verdict: javac 27.0.1.1 accept h=883d46fae838bbe8
import java.util.Optional;

class NestedOptionalType {
    Optional<Optional<String>> field;

    Optional<Optional<Integer>> method() {
        return Optional.empty();
    }
}
