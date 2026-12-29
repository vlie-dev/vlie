//! tests: J09017 nested-raw-callback-ownership
//! xlint: unchecked
//! verdict: javac 27.0.1.1 accept h=89ce79f4d0487574 compiler.warn.prob.found.req(compiler.misc.unchecked.assign,-)@42:28 compiler.warn.unchecked.meth.invocation.applied(-,kindname.method)@42:34 compiler.warn.prob.found.req(compiler.misc.unchecked.assign,-)@45:32 compiler.warn.unchecked.meth.invocation.applied(-,kindname.method)@45:32 compiler.warn.prob.found.req(compiler.misc.unchecked.assign,-)@45:38 compiler.warn.unchecked.meth.invocation.applied(-,kindname.method)@45:38 compiler.warn.prob.found.req(compiler.misc.unchecked.assign,-)@50:42 compiler.warn.unchecked.meth.invocation.applied(-,kindname.method)@50:42 compiler.warn.prob.found.req(compiler.misc.unchecked.assign,-)@56:33 compiler.warn.unchecked.meth.invocation.applied(-,kindname.method)@56:33 compiler.warn.prob.found.req(compiler.misc.unchecked.assign,-)@61:33 compiler.warn.unchecked.meth.invocation.applied(-,kindname.method)@61:33 compiler.warn.prob.found.req(compiler.misc.unchecked.assign,-)@64:33 compiler.warn.unchecked.meth.invocation.applied(-,kindname.method)@64:33 compiler.warn.unchecked.meth.invocation.applied(-,kindname.method)@64:44 compiler.warn.prob.found.req(compiler.misc.unchecked.assign,-)@64:45 compiler.warn.prob.found.req(compiler.misc.unchecked.assign,-)@71:28 compiler.warn.prob.found.req(compiler.misc.unchecked.assign,-)@74:42
import java.util.List;
import java.util.Map;
import java.util.function.Function;
import java.util.function.Supplier;

@SuppressWarnings("rawtypes")
class NestedCalls {
    static <T> List<T> inner(Function<String, List<T>> f) {
        return null;
    }

    static <U> U id(U x) {
        return x;
    }

    static <U> List<U> idList(List<U> x) {
        return x;
    }

    static <A, B> Map<A, B> inferMap(Function<A, List<B>> fn) {
        return null;
    }

    static <T> List<T> supList(Supplier<List<T>> s) {
        return s.get();
    }

    static <T> List<T> pass(List<T> l) {
        return l;
    }

    // Condition: unchecked conversion inside a joined nested call's callback
    // belongs only to the nested invocation (not an enclosing bare-T `id`),
    // while an outer `idList(List<U>)` sees the nested call's erased `List`.
    // Block, conditional, and poly-call lambda results suppress `J09011` only
    // when the enclosing invocation owns `J09017`, whereas assignment-context
    // lambdas keep `J09011`.
    void run(List raw, boolean flag, List<String> typed) {
        List<String> a = id(inner(s -> raw));
//                         ^ J09011 erased-invocation-result
//                               ^ J09017 nested-raw-callback-ownership
        List<String> b = idList(inner(s -> raw));
//                             ^ J09017 nested-raw-callback-ownership
//                             ^ J09011 erased-invocation-result
//                                   ^ J09017 nested-raw-callback-ownership
//                                   ^ J09011 invocation-argument
        Map<String, Integer> c = inferMap(x -> {
//                                       ^ J09017 nested-raw-callback-ownership
//                                       ^ J09011 erased-invocation-result
            String s = x;
            return raw;
        });
        List<String> d = supList(() -> {
//                              ^ J09017 nested-raw-callback-ownership
//                              ^ J09011 erased-invocation-result
            return raw;
        });
        List<String> e = supList(() -> flag ? raw : typed);
//                              ^ J09017 nested-raw-callback-ownership
//                              ^ J09011 erased-invocation-result
        List<String> f = supList(() -> pass(raw));
//                              ^ J09017 nested-raw-callback-ownership
//                              ^ J09011 erased-invocation-result
//                                         ^ J09017 nested-raw-callback-ownership
//                                          ^^^ J09011 invocation-argument
        // Near miss: target-only unchecked conversion on `id(raw)` emits only
        // `J09011`, never `J09017`.
        List<String> g = id(raw);
//                         ^ J09011 raw-value-to-parameterized-type
        // Near miss: assignment-context lambda keeps `J09011` on its result.
        Supplier<List<String>> h = () -> raw;
//                                       ^^^ J09011 assignment-context
    }
}
