//! tests: J11003 generic-candidate-neither-compatible-lambda
//! verdict: javac 27.0.1.1 reject h=a6724f75ecda8ec4 compiler.err.cant.apply.symbol(compiler.misc.infer.no.conforming.assignment.exists,kindname.method)@10:24 compiler.err.cant.apply.symbol(compiler.misc.infer.no.conforming.assignment.exists,kindname.method)@13:20 compiler.err.cant.apply.symbol(compiler.misc.infer.no.conforming.assignment.exists,kindname.method)@16:9 compiler.err.lambda.body.neither.value.nor.void.compatible@16:22
import java.util.function.Function;
import java.util.function.Supplier;
class MixedSiblings {
    static <R> R read(Function<String,R> f) { return null; }
    static <R> R supply(Supplier<R> f) { return null; }
    static <R> void consume(Function<String,R> f) {}
    void check(int flag) {
        var explicit = read((String x) -> { switch(flag) { case 0: return; default: return x; } });
        //~^ J11003 generic-candidate-neither-compatible-lambda
        int e = explicit;
        var zero = supply(() -> { switch(flag) { case 0: return; default: return "x"; } });
        //~^ J11003 generic-candidate-neither-compatible-lambda
        int z = zero;
        consume(x -> { switch(flag) { case 0: return; default: return x; } });
        //~^ J10007 generic-function-type
        //~^^ J11003 generic-candidate-neither-compatible-lambda
    }
}
