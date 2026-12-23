//! tests: J43003 off-by-default
//! expect: none
//! verdict: javac 25.0.5 accept h=9a4e4792ea2eae3e
import java.util.List;
import java.util.Map;
import java.util.Optional;

class OptionalOfCollection {
    Optional<List<String>> list;
    Optional<String[]> array() { return Optional.empty(); }
    Optional<Map<String, Integer>> map() { return Optional.empty(); }
}
