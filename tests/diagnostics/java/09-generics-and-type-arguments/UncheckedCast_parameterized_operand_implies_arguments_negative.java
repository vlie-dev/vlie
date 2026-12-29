//! tests: J09012 parameterized-operand-implies-arguments
//! xlint: unchecked
//! expect: none
//! verdict: javac 27.0.1.1 accept h=6801cf7b5029a988
import java.util.ArrayList;
import java.util.Collection;
import java.util.List;
import java.util.Map;
import java.util.TreeMap;

class Casts {
    <T, K, V> void run(List<T> list, ArrayList<T> array, Map<K, V> map, Object any) {
        ArrayList<T> a = (ArrayList<T>) list;
        Collection<T> b = (Collection<T>) array;
        List<?> c = (List<?>) any;
        TreeMap<K, V> d = (TreeMap<K, V>) map;
        List<? extends T> e = (List<? extends T>) list;
        Object f = (Object) list;
        String g = (String) any;
    }
}
