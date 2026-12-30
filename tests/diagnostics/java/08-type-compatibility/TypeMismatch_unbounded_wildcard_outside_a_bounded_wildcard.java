//! verdict: javac 27.0.1.1 reject h=2e7da114508435d0 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@6:50
import java.util.List;

class Containment {
    void f(List<?> items) {
        Iterable<? extends Iterable<?>> nested = items;
//                                               ^ J08001 unbounded-wildcard-outside-a-bounded-wildcard
        Iterable<? extends Object> anything = items;
    }
}
