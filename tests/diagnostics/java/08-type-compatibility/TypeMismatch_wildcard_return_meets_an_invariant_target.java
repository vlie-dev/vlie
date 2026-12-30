//! tests: J08001 wildcard-return-meets-an-invariant-target
//! verdict: javac 27.0.1.1 reject h=0a590918a7d480f6 compiler.err.prob.found.req(compiler.misc.infer.no.conforming.instance.exists,-)@12:29 compiler.err.prob.found.req(compiler.misc.infer.no.conforming.instance.exists,-)@13:30 compiler.err.prob.found.req(compiler.misc.infer.no.conforming.instance.exists,-)@14:38
import java.util.List;
import java.util.Map;

class T {
    static <X> List<? extends X> ext(X x) { return null; }
    static <X> List<? super X> sup(X x) { return null; }
    static <X> Map<X, ? extends X> map(X x) { return null; }

    void f() {
        List<Number> a = ext(1); //~ J08001 wildcard-return-meets-an-invariant-target
        List<Integer> b = sup(1); //~ J08001 wildcard-return-meets-an-invariant-target
        Map<Integer, Integer> c = map(1); //~ J08001 wildcard-return-meets-an-invariant-target
    }
}
