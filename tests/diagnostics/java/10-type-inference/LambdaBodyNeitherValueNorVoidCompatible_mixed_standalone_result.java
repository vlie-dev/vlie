//! tests: J10007 generic-function-type
//! verdict: javac 27.0.1.1 reject h=4bb422ae23347362 compiler.err.cant.apply.symbol(compiler.misc.infer.no.conforming.assignment.exists,kindname.method)@8:22 compiler.err.lambda.body.neither.value.nor.void.compatible@8:32
import java.util.function.Function;

class MixedStandalone {
    static <R> R read(Function<String, R> transform) { return null; }
    void use(int flag) {
        var result = read(x -> { switch (flag) { case 0: return; default: return x; } });
        //~^ J10007 generic-function-type
        //~^^ J11003 generic-candidate-neither-compatible-lambda
        int use = result;
    }
}
