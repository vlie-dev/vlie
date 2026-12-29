//! tests: J10002 fixed-variable-bound-rewritten
//! expect: none
//! verdict: javac 27.0.1.1 accept h=9539eabc8568f034
import java.util.Collections;
import java.util.List;
import java.util.Set;
import java.util.stream.Collectors;
import java.util.stream.Stream;

interface Matcher<T> {}

interface Annot {}

class Value implements Annot {}

interface PSet<E> extends Set<E> {}

// pmd's `assertThat(annots, equalTo(singleton(new Value())))`: `equalTo`'s
// `T` has the lower bounds `PSet<Annot>` and `Set<S>`, `S` being
// `singleton`'s variable. Fixing `S` to `Value` rewrites `Set<S>` to
// `Set<Value>`, and `T` resolves to the lub of `PSet<Annot>` and
// `Set<Value>`, `Set<? extends Annot>`, not to the stale `Set<S>`.
class Rewritten {
    static <T> void assertThat(T actual, Matcher<? super T> matcher) {}

    static <T> Matcher<T> equalTo(T operand) {
        return null;
    }

    void m(PSet<Annot> annots, List<String> raw, Set<Value> plain, Stream<Value> values) {
        assertThat(annots, equalTo(Collections.singleton(new Value())));
        assertThat(annots, equalTo(plain));
        assertThat(annots, equalTo(values.collect(Collectors.toSet())));
        assertThat(annots, equalTo(raw.stream().map(s -> (Value) null).collect(Collectors.toSet())));
    }

    // elasticsearch's `GrokTests`: `Map.of`'s `V` is fixed to the least upper
    // bound of `String` and `Integer` before `equalTo`'s `T` takes the map.
    void grok(java.util.Map<String, Object> captured) {
        assertThat(captured, equalTo(java.util.Map.of("a", "a1", "b", "b1", "c", 12)));
        assertThat(captured, equalTo(java.util.Map.of("_doc", java.util.Map.of("subobjects", false))));
    }
}
