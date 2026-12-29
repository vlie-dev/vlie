//! tests: J10002 overloaded-reference-result-bounds
//! verdict: javac 27.0.1.1 reject h=51a2902fe2e3956f compiler.err.prob.found.req(compiler.misc.incompatible.bounds,-)@17:14 compiler.err.prob.found.req(compiler.misc.incompatible.bounds,-)@18:13 compiler.err.prob.found.req(compiler.misc.incompatible.eq.bounds,-)@19:13
import java.util.List;

class Probe {
    interface F<T, R> { R apply(T value); }
    static <T, R> List<R> first(F<T, List<R>> action, T arg, R r) { return null; }
    static <T, R> List<R> last(T arg, R r, F<T, List<R>> action) { return null; }
    static <T, R> List<R> both(F<T, List<R>> a, F<T, List<R>> b, T arg) { return null; }

    static List<String> strings(Integer value) { return null; }
    static List<String> strings(String value) { return null; }
    static List<Long> longs(Integer value) { return null; }
    static List<Long> longs(String value) { return null; }

    void test(Integer value) {
        first(Probe::strings, value, 1); //~ J10002 overloaded-reference-result-bounds
        last(value, 1, Probe::strings); //~ J10002 overloaded-reference-result-bounds
        both(Probe::strings, Probe::longs, value); //~ J10002 overloaded-reference-result-bounds
    }
}
