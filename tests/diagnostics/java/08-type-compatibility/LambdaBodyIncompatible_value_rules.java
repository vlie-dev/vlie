//! tests: J08009 value-not-converted
//! tests: J08009 block-without-return-for-value-target
//! verdict: javac 25.0.5 reject h=62ce6ce0c32a7076 compiler.err.prob.found.req(compiler.misc.incompatible.ret.type.in.lambda,-)@12:36 compiler.err.prob.found.req(compiler.misc.incompatible.ret.type.in.lambda,-)@15:20 compiler.err.prob.found.req(compiler.misc.incompatible.ret.type.in.lambda,-)@18:34 compiler.err.prob.found.req(compiler.misc.incompatible.ret.type.in.lambda,-)@20:39
import java.util.function.Supplier;

class Lambdas {
    interface Counter {
        Integer count();
    }

    void run() {
        Counter expression = () -> "";
//~^ J08009 value-not-converted
        Counter block = () -> {
            return "x";
//~^ J08009 value-not-converted
        };
        Supplier<String> empty = () -> { };
//~^ J08009 block-without-return-for-value-target
        Supplier<String> statements = () -> {
//~^ J08009 block-without-return-for-value-target
            int x = 1;
            x++;
        };
    }
}
