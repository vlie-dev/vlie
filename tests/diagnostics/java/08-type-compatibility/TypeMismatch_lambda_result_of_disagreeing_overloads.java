//! tests: J08001 lambda-result-of-disagreeing-overloads
//! verdict: javac 27.0.1.1 reject h=6122287fa210d77a compiler.err.prob.found.req(compiler.misc.infer.no.conforming.instance.exists,-)@49:28
// An implicitly typed lambda where two generic overloads disagree on the
// functional interface, `Function` and its subinterface `Extractor`, joins
// the selected method's inference once `Extractor` is chosen, so its result
// gives `V` and the call returns `List<String>`, which an `int` can't take
// and a `List<String>` can (JLS 18.5.2, REQ-5800). A variable the target
// already solved keeps its solution: `memoize(s -> s.name())` for a
// `Supplier<Name>` returns one, though the lambda gives a `JavacName`.
import java.util.Collection;
import java.util.List;
import java.util.function.Function;

class Calls {
    interface Extractor<F, T> extends Function<F, T> {}

    static class Box<S> {
        <V> List<V> flatMap(Function<? super S, ? extends Collection<V>> mapper) {
            return null;
        }

        <V> List<V> flatMap(Extractor<? super S, ? extends Collection<V>> mapper) {
            return null;
        }
    }

    interface Supplier<T> {
        T get(State state);
    }

    interface Name {}

    static class JavacName implements Name {}

    static class State {
        JavacName name() {
            return null;
        }
    }

    static <T> Supplier<T> memoize(Supplier<T> f) {
        return f;
    }

    static final Supplier<Name> NAME = memoize(s -> s.name());

    void use(Box<String> box) {
        List<String> ok = box.flatMap(s -> List.of(s));
        int n = box.flatMap(s -> List.of(s));
//~^ J08001 lambda-result-of-disagreeing-overloads
    }
}
