//! tests: J43005 optional-outside-collection
//! expect: none
//! enable: J43005
//! verdict: javac 27.0.1.1 accept h=e58fb9ed877e2ec0
import java.util.List;
import java.util.Map;
import java.util.Optional;

class OptionalAsCollectionElement_negative {
    List<String> list;
    Map<String, Integer> values;
    Optional<String> text;
    // A type that isn't a collection or map keeps its Optional argument.
    Holder<Optional<String>> holder;

    static class Holder<T> {}
}
