//! tests: J10002 numeric-conditional-lambda-result-promotes
//! verdict: javac 27.0.1.1 reject h=856258c525613e24 compiler.err.prob.found.req(compiler.misc.incompatible.bounds,-)@15:24 compiler.err.prob.found.req(compiler.misc.incompatible.bounds,-)@19:24
// A conditional whose operands are both numeric has their promoted type (JLS
// 15.25.2), so the lambda body gives `V` the lower bound `Double` alone,
// which meets no `Float`, and `Long`, which meets no `Integer`.
import java.util.Map;
import java.util.function.Function;

class Weights {
    static <V> Map<String, V> tabulate(Function<? super String, ? extends V> f) {
        return Map.of();
    }

    Map<String, Float> narrowerThanDouble(boolean zero) {
        return tabulate(n -> zero ? 0.0f : 1.0); //~ J10002 numeric-conditional-lambda-result-promotes
    }

    Map<String, Integer> narrowerThanLong(boolean zero) {
        return tabulate(n -> zero ? 0 : 1L); //~ J10002 numeric-conditional-lambda-result-promotes
    }
}
