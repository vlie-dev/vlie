//! tests: J11003 unbounded-wildcard-without-declared-bound
//! verdict: javac 27.0.1.1 reject h=02f6f0f9c47bb8c7 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@13:39
import java.util.List;

interface Description {}

interface Parameters<T> extends List<T> {}

class Substituting {
    Substituting(Object owner, List<? extends Description> parameters) {}

    static Substituting of(Parameters<?> parameters) {
        return new Substituting(null, parameters);
//                                    ^^^^^^^^^^ J11003 unbounded-wildcard-without-declared-bound
    }
}
