//! verdict: javac 27.0.1.1 reject h=8f24ce3b2297983b compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@12:21
import java.util.Optional;

class A {
    static class S<T extends String> {
        T p() { return null; }
    }

    void m(Optional<S> o) {
        var result = o.map(S::p).get();
        String s = result;
        Integer i = result;
        //~^ J08001 raw-bounded-method-reference
    }
}
