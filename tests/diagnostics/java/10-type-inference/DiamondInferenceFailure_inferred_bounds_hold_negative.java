//! tests: J10001 inferred-bounds-hold
//! expect: none
//! verdict: javac 27.0.1.1 accept h=38a48c781c413db4
import java.util.ArrayList;
import java.util.Comparator;
import java.util.HashMap;
import java.util.List;
import java.util.Map;
import java.util.Set;
import java.util.TreeSet;

class Boxes {
    static class Numbered<T extends Number> {
        Numbered(T value) {
        }
    }

    static class Same<T> {
        Same(List<T> first, List<T> second) {
        }
    }

    static class Wide<T> {
        Wide(List<? super T> sink, List<? extends T> source) {
        }
    }

    static class Labeled<T> {
        Labeled(T value, String label) {
        }

        <U> Labeled(T value, U tag, int size) {
        }
    }

    static class Ordered<T extends Comparable<T>> {
        Ordered(T value) {
        }
    }

    void make(List<Integer> ints, List<Number> nums, List<? extends Integer> some) {
        Numbered<?> a = new Numbered<>(1);
        Numbered<Integer> b = new Numbered<>(2);
        Same<Integer> c = new Same<>(ints, ints);
        Wide<Integer> d = new Wide<>(nums, ints);
        Wide<?> e = new Wide<>(nums, some);
        Labeled<Long> f = new Labeled<>(3L, "x");
        Labeled<Long> g = new Labeled<>(3L, 'c', 4);
        Ordered<String> h = new Ordered<>("o");
        Set<String> set = new TreeSet<>(Comparator.reverseOrder());
        Map<String, List<Integer>> map = new HashMap<>();
        List<Integer> copy = new ArrayList<>(ints);
        List<Integer> sized = new ArrayList<>(4);
        Same<Integer> inArgument = take(new Same<>(ints, new ArrayList<>()));
        Runnable r = new Labeled<>(1, "anonymous") {}::hashCode;
    }

    <T> Same<T> take(Same<T> same) {
        return same;
    }
}
