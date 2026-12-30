//! tests: J08007 provably-distinct-parameterizations
//! verdict: javac 27.0.1.1 reject h=1964ca289d8b926a compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@8:41 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@10:36
import java.util.ArrayList;
import java.util.List;

class Casts {
    Object run(List<Integer> integers) {
        Object strings = (List<String>) integers;
//~^ J08007 provably-distinct-parameterizations
        return (ArrayList<String>) new ArrayList<Object>() { };
//~^ J08007 provably-distinct-parameterizations
    }
}
