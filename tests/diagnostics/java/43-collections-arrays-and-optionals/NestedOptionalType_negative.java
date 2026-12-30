//! tests: J43004 optional-of-other-type
//! expect: none
//! enable: J43004
//! verdict: javac 27.0.1.1 accept h=10a8be431754d417
import java.util.Optional;

class NestedOptionalType_negative {
    Optional<String> text;
    Optional<Integer> number() { return Optional.empty(); }
    // A wrapper that merely mentions Optional isn't an Optional of one.
    Optional<Holder<Optional<String>>> holder;

    static class Holder<T> {}
}
