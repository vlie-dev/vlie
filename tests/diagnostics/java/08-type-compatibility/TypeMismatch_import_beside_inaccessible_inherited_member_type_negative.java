//! tests: J08001 import-beside-inaccessible-inherited-member-type
//! expect: none
//! from: spring-framework ManagedMapTests
//! verdict: javac 27.0.1.1 accept h=b8dc0b375189ef82
// ===== file: lib/Base.java =====
package lib;

public class Base<K, V> {
    static class Entry<K, V> {}
}
// ===== file: app/Sub.java =====
package app;

import java.util.Map;
import java.util.Map.Entry;

import lib.Base;

class Sub<K, V> extends Base<K, V> {
    Entry<String, String> field = Map.entry("a", "b");

    static <K, V> Sub<K, V> ofEntries(Entry<? extends K, ? extends V> entry) {
        return new Sub<>();
    }

    static Sub<String, String> use() {
        return Sub.ofEntries(Map.entry("a", "b"));
    }
}
