//! release: 10
//! verdict: javac 27.0.1.1 reject h=72bf24feca0a3325 compiler.err.feature.not.supported.in.source.plural(compiler.misc.feature.var.syntax.in.implicit.lambda,-)@6:52
import java.util.function.BiFunction;

class Lambdas {
    BiFunction<String, String, String> join = (var a, var b) -> a + b;
//                                             ^^^ J27014 var-lambda-parameter-below-release-11
}
