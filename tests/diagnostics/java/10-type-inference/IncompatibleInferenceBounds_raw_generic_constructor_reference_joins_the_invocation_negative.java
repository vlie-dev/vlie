//! tests: J10002 raw-generic-constructor-reference-joins-the-invocation
//! expect: none
//! verdict: javac 27.0.1.1 accept h=ff9a4e3a35badc30
// `LinkedHashMap::new` is an inexact reference to a generic class written
// raw: the class's fresh type variables join `collect`'s inference as a
// diamond's would, so `R` is a `LinkedHashMap`, from the target or on its
// own, the accumulator's `map` resolves `put`, and `LinkedHashMap::putAll`
// fits the combiner (JLS 15.13.1, 18.2.1, REQ-5836).
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;

class RawGenericConstructorReferenceJoinsTheInvocation {
    Map<String, Integer> targeted(List<String> words) {
        return words.stream().collect(LinkedHashMap::new, (map, w) -> map.put(w, w.length()), LinkedHashMap::putAll);
    }

    int standalone(List<String> words) {
        return words.stream().collect(LinkedHashMap::new, (map, w) -> map.put(w, w.length()), LinkedHashMap::putAll).size();
    }
}
