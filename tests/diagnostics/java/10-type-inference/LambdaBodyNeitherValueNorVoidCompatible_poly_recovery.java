//! tests: J11003 generic-candidate-neither-compatible-lambda
//! verdict: javac 27.0.1.1 reject h=1f61c624874b2906 compiler.err.cant.apply.symbol(compiler.misc.infer.no.conforming.assignment.exists,kindname.method)@7:27 compiler.err.lambda.body.neither.value.nor.void.compatible@7:37 compiler.err.cant.apply.symbol(compiler.misc.infer.no.conforming.assignment.exists,kindname.method)@10:27 compiler.err.lambda.body.neither.value.nor.void.compatible@10:44 compiler.err.cant.apply.symbol(compiler.misc.infer.no.conforming.assignment.exists,kindname.method)@13:24 compiler.err.lambda.body.neither.value.nor.void.compatible@13:56
import java.util.function.Function;
class PolyRecovery {
    static <R> R read(Function<String,R> f) { return null; }
    void check(boolean flag, int n) {
        var fallthrough = read(x -> { if(flag) return x; });
        //~^ J10007 generic-function-type
        //~^^ J11003 generic-candidate-neither-compatible-lambda
        var conditional = read(flag ? x -> { if(flag) return; return x; } : x -> x);
        //~^ J10007 generic-function-type
        //~^^ J11003 generic-candidate-neither-compatible-lambda
        var switched = read(switch(n) { case 0 -> x -> { if(flag) return; return x; }; default -> x -> x; });
        //~^ J10007 generic-function-type
        //~^^ J11003 generic-candidate-neither-compatible-lambda
    }
}
