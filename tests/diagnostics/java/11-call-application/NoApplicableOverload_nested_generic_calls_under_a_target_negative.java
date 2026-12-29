//! tests: J11002 nested-generic-calls-under-a-target
//! expect: none
//! verdict: javac 27.0.1.1 accept h=56e7c09bfcb7c03b
import static java.util.Arrays.asList;

import java.util.AbstractMap.SimpleImmutableEntry;
import java.util.Collection;
import java.util.HashSet;
import java.util.LinkedHashSet;
import java.util.List;
import java.util.Map.Entry;
import java.util.Set;

class Nested {
    static <K, V> Entry<K, V> entry(K k, V v) {
        return new SimpleImmutableEntry<>(k, v);
    }

    @SafeVarargs
    static <E> HashSet<E> set(E... es) {
        return new HashSet<>();
    }

    static void run() {
        List<Entry<String, Collection<Integer>>> list = asList(entry("a", set(1)));
        Set<Entry<String, Collection<Integer>>> one = new LinkedHashSet<>(asList(entry("a", set(1))));
        Set<Entry<String, Collection<Integer>>> two =
                new LinkedHashSet<>(asList(entry("a", set(1)), entry("b", set(2))));
    }
}
