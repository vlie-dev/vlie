//! enable: J43003
//! verdict: javac 25.0.5 accept h=b6c7f03dcaa35413
import java.util.List;
import java.util.Map;
import java.util.Optional;

class OptionalOfCollection {
    Optional<List<String>> list; //~ J43003 optional-of-container
    Optional<String[]> array() { return Optional.empty(); } //~ J43003 optional-of-container
    Optional<Map<String, Integer>> map() { return Optional.empty(); } //~ J43003 optional-of-container
}
