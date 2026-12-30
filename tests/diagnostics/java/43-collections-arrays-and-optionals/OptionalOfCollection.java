//! enable: J43003
//! verdict: javac 27.0.1.1 accept h=788918e8114f74bd
import java.util.List;
import java.util.Map;
import java.util.Optional;

class OptionalOfCollection {
    Optional<List<String>> list; //~ J43003 optional-of-container
    Optional<String[]> array() { return Optional.empty(); } //~ J43003 optional-of-container
    Optional<Map<String, Integer>> map() { return Optional.empty(); } //~ J43003 optional-of-container

    Object created() {
        return Optional.<List<String>>empty(); //~ J43003 optional-of-container
    }
}
