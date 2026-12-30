//! tests: J08001 lub-reads-object-bounded-wildcards-as-unbounded
//! expect: none
//! verdict: javac 27.0.1.1 accept h=96bb1e447969a001
import java.util.ArrayList;
import java.util.List;
import java.util.Map;

// `?` and `? extends Object` are one type argument (JLS 4.5.1), so the least
// upper bound keeps `List<?>` as an invariant argument, at any depth.
class Lists {
    static class Written extends ArrayList<List<? extends Object>> {}

    static class Unbounded extends ArrayList<List<?>> {}

    static <T> T pick(T a, T b) {
        return a;
    }

    void arguments(Written a, Unbounded b) {
        ArrayList<List<?>> first = pick(a, b);
        ArrayList<List<?>> second = pick(b, a);
        ArrayList<List<? extends Object>> third = pick(a, b);
        var inferred = pick(a, b);
        ArrayList<List<?>> fourth = inferred;
    }

    void conditional(boolean c, Written a, Unbounded b) {
        var either = c ? a : b;
        ArrayList<List<?>> result = either;
    }

    void nested(Map<String, List<?>[]> a, Map<String, List<? extends Object>[]> b) {
        Map<String, List<?>[]> result = pick(a, b);
    }
}
