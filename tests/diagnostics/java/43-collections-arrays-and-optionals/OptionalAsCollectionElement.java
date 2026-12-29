//! enable: J43005
//! verdict: javac 27.0.1.1 accept h=b0b3ab78a850d9a4
import java.util.List;
import java.util.Map;
import java.util.Optional;
import java.util.Set;

class OptionalAsCollectionElement {
    List<Optional<String>> list; //~ J43005 optional-collection-element
    Map<String, Optional<Integer>> values; //~ J43005 optional-collection-element
    Set<Optional<String>> set() { return null; } //~ J43005 optional-collection-element
}
