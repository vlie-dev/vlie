//! tests: J30002 inherited-primitive-overload
//! xlint: deprecation
//! expect: none
//! verdict: javac 27.0.1.1 accept h=ac4ed7c04c113718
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
// ===== file: app/Use.java =====
package app;
import lib.LongMap;
class Use {
    long run(LongMap times, long key, long value) {
        times.put(key, value);
        times.remove(key);
        return times.get(key);
    }
}
