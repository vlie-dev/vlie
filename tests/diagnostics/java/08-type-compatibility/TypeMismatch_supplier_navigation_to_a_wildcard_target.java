//! tests: J08001 supplier-navigation-to-a-wildcard-target
//! verdict: javac 27.0.1.1 reject h=1d9762cb4b782490 compiler.err.prob.found.req(compiler.misc.incompatible.bounds,-)@26:24
import java.util.List;
import java.util.function.Supplier;

// AssertJ's `AbstractIterableAssert` navigation: a supplier lambda and a
// generic method reference both bound `T`, and the target
// `ListProbe<?, List<?>, Object>` takes the result. A target whose type
// arguments contradict the lambda's result is still rejected.
class Probe<S extends Probe<S, A>, A> {
    <T extends Probe<?, ?>> T navigate(Supplier<T> normal, Supplier<T> fallback) {
        return normal.get();
    }
}

class ListProbe<S extends ListProbe<S, A, E>, A extends List<? extends E>, E> extends Probe<S, A> {
    ListProbe<?, List<?>, Object> collect() {
        return null;
    }

    ListProbe<?, List<?>, Object> accepted() {
        return navigate(() -> collect(), Concrete::empty);
    }

    ListProbe<?, List<String>, String> rejected() {
        return navigate(() -> collect(), Concrete::empty); //~ J10002
    }
}

class Concrete<E> extends ListProbe<Concrete<E>, List<? extends E>, E> {
    static <E> Concrete<E> empty() {
        return null;
    }
}
