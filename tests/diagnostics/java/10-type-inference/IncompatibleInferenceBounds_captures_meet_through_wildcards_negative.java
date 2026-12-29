//! tests: J10002 captures-meet-through-wildcards
//! expect: none
//! verdict: javac 27.0.1.1 accept h=d858c65ed1aad99a
import java.util.ArrayList;
import java.util.Collections;
import java.util.List;
import java.util.Map;

class CaptureSites {
    <T> void lower(List<? extends T> a, List<? extends T> b) {}
    <T> void same(T a, T b) {}
    <T> void one(List<T> a) {}
    <T> void bothSuper(List<? super T> a, List<? super T> b) {}
    <T> void copyish(List<? super T> dst, List<? extends T> src) {}
    <T extends Comparable<? super T>> void sort(List<T> l) {}

    void test(List<? extends Number> ext, List<? super Integer> sup, List<?> any,
              Map<?, ?> map, List<? extends String> strs, List<? super Number> nums) {
        lower(ext, ext);
        same(ext, ext);
        same(any, sup);
        one(ext);
        one(any);
        bothSuper(sup, sup);
        copyish(nums, ext);
        ext.contains(ext.get(0));
        map.get(map.keySet().iterator().next());
        Collections.sort(new ArrayList<>(strs));
        sort(strs);
        List<? extends Number> copy = new ArrayList<>(ext);
        Collections.addAll(sup, 1, 2);
        Collections.copy(nums, ext);
        Collections.reverse(any);
        Collections.swap(any, 0, 1);
    }
}
