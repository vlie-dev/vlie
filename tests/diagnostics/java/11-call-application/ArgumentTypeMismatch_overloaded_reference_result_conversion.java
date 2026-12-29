//! tests: J11003 overloaded-reference-result-conversion
//! verdict: javac 27.0.1.1 reject h=48948ba254d1cdca compiler.err.prob.found.req(compiler.misc.infer.no.conforming.assignment.exists,-)@13:15
import java.util.List;
import java.util.Set;

class Probe {
    interface F<T, R> { R apply(T value); }
    static <T, R> List<R> invoke(F<T, List<R>> action, T arg, R r) { return null; }
    static Set<String> method(Integer value) { return null; }
    static Set<String> method(String value) { return null; }

    void test(Integer value) {
        invoke(Probe::method, value, "text"); //~ J11003 overloaded-reference-result-conversion
    }
}
