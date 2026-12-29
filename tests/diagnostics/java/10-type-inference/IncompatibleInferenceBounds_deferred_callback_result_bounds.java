//! tests: J10002 deferred-callback-result-bounds
//! verdict: javac 27.0.1.1 reject h=e4f6a8a71151764a compiler.err.prob.found.req(compiler.misc.incompatible.bounds,-)@13:15 compiler.err.prob.found.req(compiler.misc.incompatible.bounds,-)@14:15
import java.util.List;

class Probe {
    interface F<T, R> { R apply(T value); }
    interface Box<X> {}
    static <T, R> List<R> invoke(F<T, List<R>> action, T arg, R r) { return null; }
    static <X> List<X> generic(Box<X> value) { return null; }
    static List<String> strings(Integer value) { return null; }

    void test(Integer value, Box<String> box) {
        invoke(Probe::generic, box, 1); //~ J10002 deferred-callback-result-bounds
        invoke(n -> strings(n), value, 1); //~ J10002 deferred-callback-result-bounds
    }
}
