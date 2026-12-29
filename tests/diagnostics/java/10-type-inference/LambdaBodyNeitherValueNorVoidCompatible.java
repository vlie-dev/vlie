//! tests: J10007 argument-returns-with-and-without-a-value
//! verdict: javac 27.0.1.1 reject h=208798b20b6d8127 compiler.err.prob.found.req(compiler.misc.incompatible.ret.type.in.lambda,-)@10:15 compiler.err.lambda.body.neither.value.nor.void.compatible@10:20
import java.util.function.Function;

class Mapper {
    static void apply(Function<String, String> f) {
    }

    void use() {
        apply(x -> {
//~^ J10007 argument-returns-with-and-without-a-value
//~^^ J08044 lone-candidate-lambda-argument
            if (x == null) {
                return;
            }
            return x.trim();
        });
    }
}
