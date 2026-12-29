//! tests: J21005 assign-final-lambda-parameter
//! verdict: javac 27.0.1.1 reject h=1f0c9021176938b7 compiler.err.final.parameter.may.not.be.assigned@8:9 compiler.err.final.parameter.may.not.be.assigned@14:9 compiler.err.final.parameter.may.not.be.assigned@20:9 compiler.err.final.parameter.may.not.be.assigned@26:9
import java.util.function.Function;
import java.util.function.IntUnaryOperator;

class Holder {
    IntUnaryOperator typedAssign = (final int a) -> {
        a = 1;
        //~^ J21005 assign-final-lambda-parameter
        return a;
    };

    IntUnaryOperator typedInc = (final int a) -> {
        a++;
        //~^ J21005 assign-final-lambda-parameter
        return a;
    };

    Function<Integer, Integer> varAssign = (final var a) -> {
        a = 1;
        //~^ J21005 assign-final-lambda-parameter
        return a;
    };

    Function<Integer, Integer> varInc = (final var a) -> {
        a++;
        //~^ J21005 assign-final-lambda-parameter
        return a;
    };
}
