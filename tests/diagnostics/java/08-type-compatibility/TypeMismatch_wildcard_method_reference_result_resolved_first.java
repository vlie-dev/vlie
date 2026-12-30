//! release: 25
//! verdict: javac 25.0.5 reject h=72d9fe39904fce25 compiler.err.prob.found.req(compiler.misc.inferred.do.not.conform.to.upper.bounds,-)@37:22 compiler.err.prob.found.req(compiler.misc.inferred.do.not.conform.to.upper.bounds,-)@41:22 compiler.err.prob.found.req(compiler.misc.inferred.do.not.conform.to.upper.bounds,-)@45:21 compiler.err.prob.found.req(compiler.misc.incompatible.bounds,-)@49:22
import java.util.List;
import java.util.Set;
import java.util.function.Function;
import java.util.function.Supplier;

// Below Java 26 a method reference's return type `List<?>` bounds `T` with its
// wildcard, so `T` is resolved before the target is read (JLS 18.5.2.1). A
// lambda's result expression is captured, and the target contradicts it.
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
        return supply(References::any); //~ J08001 wildcard-method-reference-result-resolved-first
    }

    List<String> argument() {
        return supply(References::any); //~ J08001 wildcard-method-reference-result-resolved-first
    }

    Set<O> inexact() {
        return apply(References::parse); //~ J08001 wildcard-method-reference-result-resolved-first
    }

    Set<O> lambda() {
        return supply(() -> any()); //~ J10002
    }
}
