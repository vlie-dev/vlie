//! verdict: javac 27.0.1.1 reject h=0f84444e79741b9e compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@10:56 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@12:45
import java.util.List;

class Casts {
    class Outer<S> {
        class Inner<T> {}
    }

    void run(Outer<Integer>.Inner<Long> inner, List<Integer> ints) {
        Object a = (Outer<? super Number>.Inner<Long>) inner;
        //~^ J08007 disjoint-wildcard-argument
        Object b = (List<? extends String>) ints;
        //~^ J08007 disjoint-wildcard-argument
    }
}
