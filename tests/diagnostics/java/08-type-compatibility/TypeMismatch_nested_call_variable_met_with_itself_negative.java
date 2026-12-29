//! tests: J08001 nested-call-variable-met-with-itself
//! expect: none
//! verdict: javac 27.0.1.1 accept h=97f22f747e69a2c7
// A lambda's result that collects through a nested generic call solves the
// nested `toMap`'s `K` and `U` with `collect`'s `R`: the two parameterizations
// of `R` meet a variable with itself, which bounds nothing, so `U` takes the
// method reference's `String` (micronaut's `VisitorContextUtils`).
import java.util.AbstractMap;
import java.util.Collections;
import java.util.Map;
import java.util.Optional;
import java.util.Properties;
import java.util.Set;
import java.util.stream.Collectors;

class SelfMet {
    static String get(String k) {
        return k;
    }

    static Map<String, String> system(Properties props) {
        return Optional.ofNullable(props)
                .map(properties -> properties.stringPropertyNames()
                        .stream()
                        .filter(name -> name.startsWith("x"))
                        .map(k -> new AbstractMap.SimpleEntry<>(k, get(k)))
                        .collect(Collectors.toMap(AbstractMap.SimpleEntry::getKey, AbstractMap.SimpleEntry::getValue)))
                .orElse(Collections.emptyMap());
    }

    static Map<String, String> options(Map<String, String> options) {
        return Optional.ofNullable(options)
                .map(Map::entrySet)
                .map(Set::stream)
                .map(entryStream -> entryStream.filter(e -> e.getKey().startsWith("x"))
                        .collect(Collectors.toMap(Map.Entry::getKey, Map.Entry::getValue)))
                .orElse(Collections.emptyMap());
    }
}
