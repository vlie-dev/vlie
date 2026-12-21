//! tests: J10007 argument-returns-with-and-without-a-value
//! verdict: javac 25.0.5 reject h=cb4bff2fede07f4f compiler.err.prob.found.req(compiler.misc.incompatible.ret.type.in.lambda,-)@10:15 compiler.err.lambda.body.neither.value.nor.void.compatible@10:20
import java.util.function.Function;

class Mapper {
    static void apply(Function<String, String> f) {
    }

    void use() {
        apply(x -> {
//~^ J10007 argument-returns-with-and-without-a-value
//~^^ J08009 lone-candidate-lambda-argument
            if (x == null) {
                return;
            }
            return x.trim();
        });
    }
}
