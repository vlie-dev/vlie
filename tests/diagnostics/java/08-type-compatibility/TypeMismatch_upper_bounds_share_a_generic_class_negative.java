//! tests: J08001 upper-bounds-share-a-generic-class
//! expect: none
//! verdict: javac 27.0.1.1 accept h=1001a70c713e4a47
// `R <: List<String>` from the target and `R <: Collection<V>` from `R`'s
// declared bound share `Collection`, so `V = String` (JLS 18.3.1), and the
// nested `newList()` that joins the inference is an `ArrayList<String>`, as
// eclipse-collections' `collectIf(predicate, function, HashBag.newBag())`
// is a `Bag<String>` in caffeine's tests. A `Bag` is no `Collection`, so
// the two bounds share only `Iterable`, and `R`'s target is the
// intersection `Bag<String> & Collection<String>`, each part of which bounds
// the nested `newBag()` (JLS 18.2.3).
import java.util.AbstractCollection;
import java.util.ArrayList;
import java.util.Collection;
import java.util.List;
import java.util.function.BiFunction;
import java.util.function.Function;
import java.util.function.Predicate;

interface Rich<T> extends Iterable<T> {}

interface Bag<T> extends Rich<T> {}

interface MutableBag<T> extends Bag<T>, Collection<T> {}

abstract class HashBag<T> extends AbstractCollection<T> implements MutableBag<T> {
    static <E> HashBag<E> newBag() { return null; }
}

class Probe {
    static <T> ArrayList<T> newList() { return new ArrayList<>(); }

    static <V, R extends Collection<V>> R into(R target) { return target; }

    static <V, R extends Collection<V>> R collectIf(
            Predicate<? super Integer> predicate, Function<? super Integer, ? extends V> function, R target) {
        return target;
    }

    static <P, V, R extends Collection<V>> R collectWith(
            BiFunction<? super Integer, ? super P, ? extends V> function, P parameter, R target) {
        return target;
    }

    static final BiFunction<Integer, Integer, Integer> ADD = (a, b) -> a + b;

    void use() {
        List<String> direct = into(newList());
        List<String> even = collectIf(i -> i % 2 == 0, String::valueOf, newList());
        List<String> mapped = collectIf(i -> i % 2 == 0, i -> "x" + i, newList());
        ArrayList<Integer> added = collectWith(ADD, 1, newList());
        Bag<String> bag = into(HashBag.newBag());
        Bag<String> odd = collectIf(i -> i % 2 == 1, String::valueOf, HashBag.newBag());
    }
}
