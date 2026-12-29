//! tests: J43005 off-by-default
//! expect: none
//! verdict: javac 27.0.1.1 accept h=9edecba98a3e44d2
import java.util.List;
import java.util.Map;
import java.util.Optional;
import java.util.Set;

class OptionalAsCollectionElement {
    List<Optional<String>> list;
    Map<String, Optional<Integer>> values;
    Set<Optional<String>> set() { return null; }
}
