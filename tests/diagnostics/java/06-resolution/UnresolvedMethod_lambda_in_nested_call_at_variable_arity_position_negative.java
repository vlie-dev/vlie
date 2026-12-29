//! tests: J06005 lambda-in-nested-call-at-variable-arity-position
//! expect: none
//! verdict: javac 27.0.1.1 accept h=b541eb0eb68af170
// A nested generic call holding an implicitly typed lambda sits at a
// variable-arity position, or in a diamond's argument: its `T` is inferred
// with the enclosing call, so `it` is an `S` and `o` an `Entry`, never
// `Object` from a solve of the nested call alone (pmd's
// `NodeStreamBlanketTest`, `TextTimingReportRenderer`).
import java.util.Comparator;
import java.util.Map;
import java.util.Map.Entry;
import java.util.Set;
import java.util.TreeSet;
import java.util.concurrent.atomic.AtomicLong;
import java.util.function.Predicate;

class LambdaInNestedCallAtVariableArityPosition {
    interface S {
        int count();
    }

    static class Prop<T> {}

    static <T> Prop<T> prop(Predicate<? super T> predicate) {
        return null;
    }

    @SafeVarargs
    static <T> void check(T input, Prop<? super T> first, Prop<? super T>... more) {}

    void oneVararg(S s) {
        check(s, prop(it -> true), prop(it -> it.count() == 0));
    }

    void twoVarargs(S s) {
        check(s, prop(it -> true), prop(it -> it.count() == 0), prop(it -> it.count() == 1));
    }

    static class Timed {
        final AtomicLong selfTimeNanos = new AtomicLong();
    }

    void render(Map<String, Timed> labeled) {
        Set<Entry<String, Timed>> sorted =
                new TreeSet<>(Comparator.comparingLong(o -> o.getValue().selfTimeNanos.get()));
        sorted.addAll(labeled.entrySet());
    }
}
