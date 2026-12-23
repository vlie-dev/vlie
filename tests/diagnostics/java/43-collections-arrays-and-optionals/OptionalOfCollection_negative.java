//! tests: J43003 optional-of-other-type
//! expect: none
//! enable: J43003
//! verdict: javac 25.0.5 accept h=53ad7fc316828f25
import java.util.List;
import java.util.Optional;

class OptionalOfCollection_negative {
    Optional<String> text;
    Optional<StringBuilder> builder;
    // A list of Optionals is another code's advice.
    List<Optional<String>> list;
    Optional<Object> object() { return Optional.empty(); }
}
