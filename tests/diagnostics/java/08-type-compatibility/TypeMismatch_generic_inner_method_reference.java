//! verdict: javac 27.0.1.1 reject h=ecc03cd78fc0cb61 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@12:21
import java.util.Optional;

class X<A> {
    class P<C> {
        C get() { return null; }
    }

    void m(Optional<P<String>> o) {
        var result = o.map(P::get).get();
        String s = result;
        Integer i = result;
        //~^ J08001 generic-inner-method-reference
    }
}
