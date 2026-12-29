//! tests: J08001 bound-through-an-uninformed-variable
//! expect: none
//! verdict: javac 27.0.1.1 accept h=1f8541b3a36173f0
// For a `Set<?>` target, `R <: Set<?>` and `R extends Collection<V>` say
// nothing about `V`, so `R`'s instantiation from them alone is a guess: the
// nested `newSet()` joins the inference instead of taking it as a target
// (JLS 18.5.2), `V` is the function's `String` and `R` an
// `UnifiedSet<String>`, as eclipse-collections' `flatCollect(function,
// UnifiedSet.newSet())` is in caffeine's tests.
// ===== file: classpath/lib/lib/Rich.java =====
package lib;

import java.util.Collection;
import java.util.function.Function;

public interface Rich<T> {
    <V> Rich<V> flatCollect(Function<? super T, ? extends Iterable<V>> function);

    <V, R extends Collection<V>> R flatCollect(Function<? super T, ? extends Iterable<V>> function, R target);
}
// ===== file: classpath/lib/lib/UnifiedSet.java =====
package lib;

import java.util.HashSet;

public class UnifiedSet<T> extends HashSet<T> {
    public static <K> UnifiedSet<K> newSet() {
        return new UnifiedSet<>();
    }
}
// ===== file: Use.java =====
import java.util.List;
import java.util.Set;
import java.util.function.Function;
import lib.Rich;
import lib.UnifiedSet;

class Use {
    static void assertSetsEqual(Set<?> expected, Set<?> actual) {}

    void use(Rich<String> rich, Function<String, List<String>> function) {
        Set<?> any = rich.flatCollect(function, UnifiedSet.newSet());
        assertSetsEqual(UnifiedSet.newSet(), rich.flatCollect(function, UnifiedSet.newSet()));
        Set<String> strings = rich.flatCollect(function, UnifiedSet.newSet());
    }
}
