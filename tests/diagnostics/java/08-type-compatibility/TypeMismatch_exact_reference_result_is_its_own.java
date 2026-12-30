//! tests: J08001 exact-reference-result-is-its-own
//! verdict: javac 27.0.1.1 reject h=650d4d26a07b9180 compiler.err.prob.found.req(compiler.misc.inferred.do.not.conform.to.upper.bounds,-)@15:30
import java.util.function.Supplier;

class Probe {
    static String name() {
        return null;
    }

    static <T> T make(Supplier<T> supplier, T other) {
        return null;
    }

    void use() {
        Integer number = make(Probe::name, 1); //~ J08001 exact-reference-result-is-its-own
        Object any = make(Probe::name, 1);
    }
}
