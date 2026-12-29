//! tests: J10007 explicitly-typed-or-void-target
//! verdict: javac 27.0.1.1 reject h=3545b3983294f7bf compiler.err.prob.found.req(compiler.misc.incompatible.ret.type.in.lambda,-)@14:15 compiler.err.prob.found.req(compiler.misc.unexpected.ret.val,-)@16:16
import java.util.function.Consumer;
import java.util.function.Function;

class Mapper {
    static void apply(Function<String, String> f) {
    }

    static void accept(Consumer<String> c) {
    }

    void use() {
        apply((String x) -> { if (x == null) return; else return x; });
        //~^ J08044 lone-candidate-lambda-argument
        accept(x -> { if (x == null) return; else return x; });
        //~^ J08043 lone-candidate-lambda-argument
    }
}
