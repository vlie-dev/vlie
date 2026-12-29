//! tests: J11006 variable-arity-of-other-declared-arity
//! expect: none
//! verdict: javac 27.0.1.1 accept h=139c24abf5db09a2
// JLS 15.12.2.5 / javac Resolve.mostSpecific: both variable-arity candidates
// expand symmetrically to `max(k, a.len, b.len)` so the stricter varargs tail
// wins unambiguously in both generic and non-generic overload pairs.
import java.util.Collection;
import java.util.List;

class VarargsMostSpecific {
    @SafeVarargs
    static <T> List<T> combine(Collection<? extends T>... cols) {
        return null;
    }

    @SafeVarargs
    static <T> List<T> combine(Collection<? extends T> left, T... entries) {
        return null;
    }

    static String pickStrTail(String... a) {
        return "";
    }

    static Integer pickStrTail(String a, Object... b) {
        return 0;
    }

    static String pickObjHead(Object... a) {
        return "";
    }

    static Integer pickObjHead(Object a, String... b) {
        return 0;
    }

    void test(List<String> xs, String s) {
        List<String> combined = combine(xs);
        String r1 = pickStrTail(s);
        Integer r2 = pickObjHead(s);
        if (combined != null && r1 != null && r2 != null) {}
    }
}
