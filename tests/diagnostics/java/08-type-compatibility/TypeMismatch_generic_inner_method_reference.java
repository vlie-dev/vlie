//! verdict: javac 25.0.5 reject h=9056fee1c238c370 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@12:21
import java.util.Optional;

class X<A> {
    class P<C> {
        C get() { return null; }
    }

    void m(Optional<P<String>> o) {
        var result = o.map(P::get).get();
        String s = result;
        Integer i = result;
        //~^ J08001
    }
}
