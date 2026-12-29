//! tests: J08001 bounded-wildcard-into-an-invariant-argument
//! verdict: javac 27.0.1.1 reject h=bb7f3ca7897d42f7 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@8:26 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@9:27 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@10:33
import java.util.List;
import java.util.Map;

class T {
    void f(List<? extends Integer> e, List<? super Integer> s, Map<String, ? extends Number> m) {
        List<Number> a = e; //~ J08001 bounded-wildcard-into-an-invariant-argument
        List<Integer> b = s; //~ J08001 bounded-wildcard-into-an-invariant-argument
        Map<String, Number> c = m; //~ J08001 bounded-wildcard-into-an-invariant-argument
    }
}
