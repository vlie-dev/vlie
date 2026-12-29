//! tests: J11003 classpath-super-wildcard-return
//! expect: none
//! verdict: javac 27.0.1.1 accept h=c01ee08ec0d3416a
import java.util.Comparator;
import java.util.NavigableMap;
import java.util.TreeSet;

class Ranges {
    static <K extends Comparable<? super K>, V> int compare(NavigableMap<K, V> map, K low, K high) {
        return map.comparator().compare(low, high);
    }

    static int first(TreeSet<String> set) {
        Comparator<? super String> order = set.comparator();
        return order.compare("a", "b");
    }
}
