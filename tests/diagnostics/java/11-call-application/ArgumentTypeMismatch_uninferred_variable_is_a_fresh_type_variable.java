//! tests: J11003 uninferred-variable-is-a-fresh-type-variable
//! verdict: javac 27.0.1.1 reject h=915b582987f924ca compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@16:35 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@18:25 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@20:35
import java.util.List;

class Probe {
    static <T extends Comparable<T>> T make() {
        return null;
    }

    static <A extends List<B>, B extends List<A>> A pair() {
        return null;
    }

    void use() {
        var made = make();
        int self = made.compareTo(made); //~ J11003 uninferred-variable-is-a-fresh-type-variable
        int pair = make().compareTo(make());
        Thread thread = made; //~ J08001
        var cycle = pair();
        Thread element = cycle.get(0); //~ J08001
    }
}
