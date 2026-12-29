//! verdict: javac 27.0.1.1 reject h=855a9cc7e2fc681a compiler.err.cant.apply.symbol(compiler.misc.infer.no.conforming.assignment.exists,kindname.method)@9:9 compiler.err.lambda.body.neither.value.nor.void.compatible@9:18
import java.util.function.Function;

class Mapper {
    static <T> void map(Function<String, T> f) {
    }

    void use() {
        map(x -> { if (x == null) return; else return x; });
        //~^ J10007 generic-function-type
        //~^^ J11003 generic-candidate-neither-compatible-lambda
    }
}
