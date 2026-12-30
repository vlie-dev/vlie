//! verdict: javac 27.0.1.1 reject h=6a2920547a771b69 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@10:39 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@12:25
import java.util.List;

class Casts {
    <T extends List<T>> T self() {
        return null;
    }

    <N extends Number> Object run(N number) {
        Object a = (List<String>) self();
        //~^ J08007 type-variable-bound
        return (String) number;
        //~^ J08007 type-variable-bound
    }
}
