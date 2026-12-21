//! verdict: javac 25.0.5 reject h=824221eb170a763c compiler.err.prob.found.req(compiler.misc.incompatible.ret.type.in.lambda,-)@14:14 compiler.err.prob.found.req(compiler.misc.incompatible.ret.type.in.lambda,-)@16:14 compiler.err.prob.found.req(compiler.misc.incompatible.ret.type.in.lambda,-)@18:14 compiler.err.prob.found.req(compiler.misc.unexpected.ret.val,-)@20:14
import java.util.function.Consumer;

class Calls {
    interface Namer {
        String name(String x);
    }

    static void name(Namer namer) {}

    static void each(Consumer<String> consumer) {}

    void run() {
        name(x -> { });
        //~^ J08009 lone-candidate-lambda-argument
        name(x -> { return; });
        //~^ J08009 lone-candidate-lambda-argument
        name((String x) -> { if (x == null) return; else return x; });
        //~^ J08009 lone-candidate-lambda-argument
        each(x -> { if (x == null) return; else return x; });
        //~^ J08009 lone-candidate-lambda-argument
    }
}
