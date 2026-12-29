//! tests: J08009 lambda-result-constrains-not-its-provisional-type
//! expect: none
//! verdict: javac 27.0.1.1 accept h=5b414714b5f6c561
// An implicitly typed lambda adds only its result expressions to the
// invocation's inference (JLS 18.2.1), never the function type it would have
// against a target the other arguments gave it alone: `toMap(i -> i, i -> i)`
// is a `Map<Integer, Integer>` collector (caffeine's `MOAT`), and `choose`'s
// `T` comes from `unify`'s `Choice<? extends State<Expr>>` (error-prone's
// `PlaceholderUnificationVisitor`).
import java.util.Map;
import java.util.function.Function;
import java.util.function.Predicate;
import java.util.stream.Collectors;
import java.util.stream.Stream;

class LambdaResultConstrainsNotItsProvisionalType {
    Map<Integer, Integer> collect(Stream<Integer> stream) {
        stream.collect(Collectors.toMap(i -> i, i -> i));
        return stream.collect(Collectors.toMap(i -> i, i -> i));
    }

    static class Choice<T> {
        Choice<T> filter(Predicate<? super T> predicate) {
            return this;
        }
    }

    static class State<T> {}

    static class Expr {}

    static Choice<? extends State<Expr>> unify(State<?> state) {
        return null;
    }

    static Expr unary(Expr expr) {
        return expr;
    }

    static <T, R> Choice<State<R>> choose(
            Function<State<?>, Choice<? extends State<? extends T>>> first, Function<T, R> finish) {
        return null;
    }

    void choose() {
        choose(s -> unify(s), expr -> unary(expr)).filter(s -> true);
    }

    static class Opaque {}

    static class Wrapper {
        <T> void transform(Class<T> type, Function<? super T, ? extends T> function) {}
    }

    static <T extends Opaque> void transform(Class<? super T> type, T value) {
        new Wrapper().transform(type, d -> value);
    }
}
