//! tests: J09017 anonymous-diamond-lambda-result
//! xlint: unchecked
//! verdict: javac 27.0.1.1 reject h=64aafac386afd03d compiler.warn.unchecked.meth.invocation.applied(-,kindname.constructor)@20:20 compiler.warn.unchecked.call.mbr.of.raw.type@20:43 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@23:32
import java.util.List;
import java.util.function.Function;

class LambdaResults {
    static class Lazy<T> {
        Lazy(Function<Object, List<T>> load) {}

        T get() {
            return null;
        }
    }

    // The lambda's raw result makes the creation unchecked, so it ignores
    // its target and the anonymous class extends the raw class.
    @SuppressWarnings("rawtypes")
    void unchecked(List raw) {
        var lazy = new Lazy<>(key -> raw) {};
        //~^ J09017 anonymous-diamond-lambda-result
        //~^^ J09013 constructor-of-raw-type
        String value = lazy.get();
        //~^ J08001
    }

    void checked(List<String> strings) {
        var lazy = new Lazy<>(key -> strings) {};
        String value = lazy.get();
    }
}
