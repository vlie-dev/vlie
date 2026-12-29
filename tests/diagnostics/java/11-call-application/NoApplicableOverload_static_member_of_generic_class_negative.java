//! tests: J11002 static-member-of-generic-class
//! expect: none
//! verdict: javac 27.0.1.1 accept h=438a628888b4eab7
// ===== file: p/NonNull.java =====
package p;

import java.lang.annotation.ElementType;
import java.lang.annotation.Target;

@Target(ElementType.TYPE_USE)
@interface NonNull {}
// ===== file: p/Pair.java =====
package p;

public final class Pair<A, B> {}
// ===== file: p/Table.java =====
package p;

import java.util.Iterator;
import java.util.Map;

public final class Table<K, V> implements Iterable<Pair<K, V>> {
    public Iterator<Pair<K, V>> iterator() {
        return null;
    }

    @SafeVarargs
    public static <K, V> Table<K, V> ofEntries(Map.@NonNull Entry<? extends K, ? extends V> @NonNull ... entries) {
        return null;
    }

    @SafeVarargs
    public static <K, V> Table<K, V> ofEntries(@NonNull Pair<? extends K, ? extends V> @NonNull ... entries) {
        return null;
    }

    public static <K, V> Table<K, V> ofEntries(@NonNull Iterable<? extends Pair<? extends K, ? extends V>> entries) {
        return null;
    }
}
// ===== file: p/Api.java =====
package p;

class Api {
    @SafeVarargs
    static <K extends Comparable<? super K>, V> Table<K, V> table(Pair<? extends K, ? extends V>... entries) {
        return Table.ofEntries(entries);
    }
}
