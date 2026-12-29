//! release: 25
//! verdict: javac 25.0.5 reject h=cc57eaac1eb2c4bf compiler.err.prob.found.req(compiler.misc.inferred.do.not.conform.to.upper.bounds,-)@27:24
import java.util.function.Supplier;

// AssertJ's `AbstractBigDecimalAssert` navigation: the supplier lambda
// returns a raw `RawScale` and the method reference a `RawScale<?>`, and the
// result meets `Scale<O>` by unchecked conversion. A target that is no
// supertype of the result's class is still rejected.
class Probe<S extends Probe<S, A>, A> {
    <T extends Probe<?, ?>> T navigate(Supplier<T> normal, Supplier<T> fallback) {
        return normal.get();
    }

    S state(Probe<?, ?> previous) {
        return null;
    }
}

class Origin<O extends Origin<O>> extends Probe<O, Integer> {
    @SuppressWarnings({"rawtypes", "unchecked"})
    Scale<O> accepted() {
        return navigate(() -> new RawScale().state(this), RawScale::empty);
    }

    @SuppressWarnings({"rawtypes", "unchecked"})
    Origin<O> rejected() {
        return navigate(() -> new RawScale().state(this), RawScale::empty); //~ J08001 supplier-navigation-of-a-raw-result
    }
}

class Scale<O extends Origin<O>> extends Probe<Scale<O>, Integer> {}

class ConcreteOrigin extends Origin<ConcreteOrigin> {}

class RawScale<X> extends Scale<ConcreteOrigin> {
    @Override
    @SuppressWarnings("rawtypes")
    RawScale<X> state(Probe previous) {
        return null;
    }

    static RawScale<?> empty() {
        return null;
    }
}
