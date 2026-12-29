//! tests: J08009 value-not-converted
//! tests: J08044 block-without-return-for-value-target
//! verdict: javac 27.0.1.1 reject h=ab83471cc28c1a88 compiler.err.prob.found.req(compiler.misc.incompatible.ret.type.in.lambda,-)@12:36 compiler.err.prob.found.req(compiler.misc.incompatible.ret.type.in.lambda,-)@15:20 compiler.err.prob.found.req(compiler.misc.incompatible.ret.type.in.lambda,-)@18:34 compiler.err.prob.found.req(compiler.misc.incompatible.ret.type.in.lambda,-)@20:39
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
//~^ J08044 block-without-return-for-value-target
        Supplier<String> statements = () -> {
//~^ J08044 block-without-return-for-value-target
            int x = 1;
            x++;
        };
    }
}
