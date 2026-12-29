//! tests: J43003 optional-of-other-type
//! expect: none
//! enable: J43003
//! verdict: javac 27.0.1.1 accept h=a1c4340fa09ae59c
import java.util.List;
import java.util.Optional;

class OptionalOfCollection_negative {
    Optional<String> text;
    Optional<StringBuilder> builder;
    // A list of Optionals is another code's advice.
    List<Optional<String>> list;
    Optional<Object> object() { return Optional.empty(); }

    Object created(List<String> names) {
        Optional<String> explicit = Optional.<String>empty();
        // A type argument inference supplies isn't written, so none is read.
        return Optional.of(names);
    }
}
