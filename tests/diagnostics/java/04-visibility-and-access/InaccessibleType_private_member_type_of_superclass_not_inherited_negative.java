//! tests: J04006 private-member-type-of-superclass-not-inherited
//! expect: none
//! verdict: javac 27.0.1.1 accept h=32b4ec867a66f55a
import java.util.Collections;
import java.util.Comparator;
import java.util.Map.Entry;
import java.util.Properties;
import java.util.Set;
import java.util.TreeSet;

// spring's `SortedProperties`: `Hashtable` declares a private member class
// `Entry`, which `Properties` doesn't inherit (JLS 8.5) and which hides
// `Map.Entry` inside `Hashtable`, so `Entry` in a `Properties` subclass is
// the imported `Map.Entry`.
class SortedProps extends Properties {
    private static final Comparator<Object> keyComparator =
            (key1, key2) -> String.valueOf(key1).compareTo(String.valueOf(key2));

    private static final Comparator<Entry<Object, Object>> entryComparator =
            Entry.comparingByKey(keyComparator);

    @Override
    public Set<Entry<Object, Object>> entrySet() {
        Set<Entry<Object, Object>> sortedEntries = new TreeSet<>(entryComparator);
        sortedEntries.addAll(super.entrySet());
        return Collections.synchronizedSet(sortedEntries);
    }
}

class Base {
    private static class Node {}

    static class Open {}
}

class Derived extends Base {
    // `Open` is inherited; the private `Node` isn't, so the top-level
    // `Node` below is the one this body names.
    Open open = new Open();
    Node node = new Node();
}

class Node {}
