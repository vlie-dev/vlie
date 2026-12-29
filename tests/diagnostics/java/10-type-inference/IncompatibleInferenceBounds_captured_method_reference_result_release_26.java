//! release: 26
//! verdict: javac 26.0.2.1 reject h=1055ea36a1a7e97e compiler.err.prob.found.req(compiler.misc.incompatible.bounds,-)@36:22 compiler.err.prob.found.req(compiler.misc.incompatible.bounds,-)@40:22 compiler.err.prob.found.req(compiler.misc.incompatible.bounds,-)@44:21 compiler.err.prob.found.req(compiler.misc.incompatible.bounds,-)@48:22
import java.util.List;
import java.util.Set;
import java.util.function.Function;
import java.util.function.Supplier;

// From Java 26 a method reference's return type `List<?>` is captured before it
// bounds `T`, as a lambda's result expression is, so the target contradicts it.
class References<O> {
    static List<?> any() {
        return null;
    }

    static List<?> parse(String s) {
        return null;
    }

    static List<?> parse(Integer i) {
        return null;
    }

    static <T> T supply(Supplier<T> s) {
        return s.get();
    }

    static <T> T apply(Function<String, T> f) {
        return f.apply("");
    }

    List<?> accepted() {
        return supply(References::any);
    }

    Set<O> exact() {
        return supply(References::any); //~ J10002 captured-method-reference-result
    }

    List<String> argument() {
        return supply(References::any); //~ J10002 captured-method-reference-result
    }

    Set<O> inexact() {
        return apply(References::parse); //~ J10002 captured-method-reference-result
    }

    Set<O> lambda() {
        return supply(() -> any()); //~ J10002
    }
}
