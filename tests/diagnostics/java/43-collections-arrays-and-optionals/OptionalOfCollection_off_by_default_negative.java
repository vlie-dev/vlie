//! tests: J43003 off-by-default
//! expect: none
//! verdict: javac 27.0.1.1 accept h=995652d4b8e75d7c
import java.util.List;
import java.util.Map;
import java.util.Optional;

class OptionalOfCollection {
    Optional<List<String>> list;
    Optional<String[]> array() { return Optional.empty(); }
    Optional<Map<String, Integer>> map() { return Optional.empty(); }

    Object created() {
        return Optional.<List<String>>empty();
    }
}
