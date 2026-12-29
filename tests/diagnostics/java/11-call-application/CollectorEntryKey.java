//! from: openjdk-21/Headers.java, openjdk-25/Headers.java
//! tests: J11003 collector-diamond-result
//! expect: none
//! verdict: javac 27.0.1.1 accept h=af6813c530ccb058
import java.util.LinkedList;
import java.util.List;
import java.util.Map;
import java.util.stream.Collectors;

class CollectorEntryKey {
    void copy(Map<String, List<String>> source, Map<String, List<String>> target) {
        var result = source.entrySet().stream().collect(Collectors.toUnmodifiableMap(
                Map.Entry::getKey, entry -> new LinkedList<>(entry.getValue())));
        target.putAll(result);
    }
}
