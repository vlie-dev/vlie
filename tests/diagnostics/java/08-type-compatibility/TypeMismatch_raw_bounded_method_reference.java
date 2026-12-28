//! verdict: javac 25.0.5 reject h=4af3687325113a1a compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@12:21
import java.util.Optional;

class A {
    static class S<T extends String> {
        T p() { return null; }
    }

    void m(Optional<S> o) {
        var result = o.map(S::p).get();
        String s = result;
        Integer i = result;
        //~^ J08001
    }
}
