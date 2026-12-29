//! tests: J11006 generic-over-wildcard-parameter
//! expect: none
//! verdict: javac 27.0.1.1 accept h=e353e7048c143e32
// ===== file: t/Truth.java =====
package t;
public final class Truth {
    public static Object assertThat(Object actual) { return null; }
    public static Object assertThat(java.util.Map<?, ?> actual) { return null; }
    public static Object assertThat(Iterable<?> actual) { return null; }
}
// ===== file: t/MapSubject.java =====
package t;
public final class MapSubject {
    public static <K, V> Object assertThat(java.util.Map<K, V> actual) { return null; }
}
// ===== file: t/ListSubject.java =====
package t;
public final class ListSubject {
    public static <E> Object assertThat(java.util.List<? extends E> actual) { return null; }
}
// ===== file: Asserts.java =====
import static t.ListSubject.assertThat;
import static t.MapSubject.assertThat;
import static t.Truth.assertThat;

import java.util.List;
import java.util.Map;

class Asserts {
    void run(Map<String, Integer> map, List<String> list) {
        assertThat(map);
        assertThat(list);
    }
}
