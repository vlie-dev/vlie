//! verdict: javac 27.0.1.1 reject h=29a979429c12bc1c compiler.err.prob.found.req(compiler.misc.incompatible.ret.type.in.lambda,-)@14:14 compiler.err.prob.found.req(compiler.misc.incompatible.ret.type.in.lambda,-)@16:14 compiler.err.prob.found.req(compiler.misc.incompatible.ret.type.in.lambda,-)@18:14 compiler.err.prob.found.req(compiler.misc.unexpected.ret.val,-)@20:14
import java.util.function.Consumer;

class Calls {
    interface Namer {
        String name(String x);
    }

    static void name(Namer namer) {}

    static void each(Consumer<String> consumer) {}

    void run() {
        name(x -> { });
        //~^ J08044 lone-candidate-lambda-argument
        name(x -> { return; });
        //~^ J08044 lone-candidate-lambda-argument
        name((String x) -> { if (x == null) return; else return x; });
        //~^ J08044 lone-candidate-lambda-argument
        each(x -> { if (x == null) return; else return x; });
        //~^ J08043 lone-candidate-lambda-argument
    }
}
