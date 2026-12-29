//! tests: J27015 var-lambda-parameter-below-release-10
//! release: 9
//! verdict: javac 27.0.1.1 reject h=27905e58ffa0d961 compiler.err.cant.resolve.location(compiler.misc.location,kindname.class)@7:37 compiler.warn.restricted.type.not.allowed@7:37 compiler.err.cant.resolve.location(compiler.misc.location,kindname.class)@7:44 compiler.warn.restricted.type.not.allowed@7:44
import java.util.function.BinaryOperator;

class Sums {
    BinaryOperator<Integer> plus = (var a, var b) -> a + b;
    //~^ J27015 var-lambda-parameter-below-release-10
    //~^^ J27015 var-lambda-parameter-below-release-10
    //~^^^ J06007 var-names-no-type-below-release-10
    //~^^^^ J06007 var-names-no-type-below-release-10
}
