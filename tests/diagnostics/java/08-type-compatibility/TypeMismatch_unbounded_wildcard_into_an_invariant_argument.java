//! tests: J08001 unbounded-wildcard-into-an-invariant-argument
//! verdict: javac 27.0.1.1 reject h=fc4bd017d90ac380 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@7:29 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@9:27 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@11:26 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@13:35
import java.util.List;

class Use {
    void run(Class<?> type, List<?> list) {
        Class<Class<?>> a = type;
//                          ^ J08001 unbounded-wildcard-into-an-invariant-argument
        List<List<?>> b = list;
//                        ^ J08001 unbounded-wildcard-into-an-invariant-argument
        List<Object> c = list;
//                       ^ J08001 unbounded-wildcard-into-an-invariant-argument
        List<? super Integer> d = list;
//                                ^ J08001 unbounded-wildcard-into-an-invariant-argument
    }
}
