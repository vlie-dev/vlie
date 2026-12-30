//! tests: J30002 inherited-primitive-overload
//! xlint: deprecation
//! expect: none
//! verdict: javac 27.0.1.1 accept h=485cfaa160e86556
// A subinterface declares no `put` of its own, so its methods of the name
// come from two depths: the deprecated boxed overloads its superinterface
// declares and the `long` ones that superinterface inherits. The strict
// phase selects the `long` ones among all of them (JLS 15.12.2.1), as
// caffeine's simulator calls `put` and `remove` on fastutil's
// `Long2ObjectSortedMap` and `add` on its `LongSortedSet`.
// ===== file: lib/LongFunction.java =====
package lib;
public interface LongFunction {
    default long put(long key, long value) { return value; }
    default long get(long key) { return key; }
    default long remove(long key) { return key; }
}
// ===== file: lib/LongMap.java =====
package lib;
public interface LongMap extends LongFunction, java.util.Map<Long, Long> {
    @Deprecated
    @Override
    default Long put(Long key, Long value) { return value; }
    @Deprecated
    @Override
    default Long get(Object key) { return null; }
    @Deprecated
    @Override
    default Long remove(Object key) { return null; }
}
// ===== file: lib/SortedLongMap.java =====
package lib;
public interface SortedLongMap extends LongMap, java.util.SortedMap<Long, Long> {}
// ===== file: lib/PlainLongMap.java =====
package lib;
public interface PlainLongMap extends LongMap {}
// ===== file: app/Use.java =====
package app;
import lib.PlainLongMap;
import lib.SortedLongMap;
class Use {
    long run(SortedLongMap sorted, PlainLongMap plain, long key, long value) {
        sorted.put(key, value);
        sorted.remove(key);
        plain.put(key, value);
        plain.remove(key);
        return sorted.get(key) + plain.get(key);
    }
}
