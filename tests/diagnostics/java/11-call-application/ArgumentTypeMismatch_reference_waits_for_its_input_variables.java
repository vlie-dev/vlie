//! tests: J11003 reference-waits-for-its-input-variables
//! verdict: javac 27.0.1.1 reject h=e3810cd083448b1f compiler.err.prob.found.req(compiler.misc.infer.no.conforming.assignment.exists,-)@20:41
import java.util.List;
import java.util.function.Function;

class Probe {
    static <X> List<X> generate(String seed) {
        return null;
    }

    static <T, R> R call(Function<T, R> function) {
        return null;
    }

    static <T, R> R apply(T value, Function<T, R> function) {
        return null;
    }

    void use() {
        List<String> unknownInput = call(Probe::generate); //~ J11003 reference-waits-for-its-input-variables
        List<String> knownInput = apply("seed", Probe::generate);
    }
}
