//! tests: J02008 repeated-on-lambda-parameter
//! verdict: javac 27.0.1.1 reject h=edd97e5448c1d2e0 compiler.err.repeated.modifier@7:15 compiler.err.repeated.modifier@9:15 compiler.err.repeated.modifier@14:15 compiler.err.repeated.modifier@16:15
import java.util.function.BiFunction;

class Holder {
    BiFunction<Integer, Integer, Integer> typed = (
        final final Integer a,
        //    ^^^^^ J02008 repeated-on-lambda-parameter
        final final Integer b
        //    ^^^^^ J02008 repeated-on-lambda-parameter
    ) -> a + b;

    BiFunction<Integer, Integer, Integer> inferred = (
        final final var a,
        //    ^^^^^ J02008 repeated-on-lambda-parameter
        final final var b
        //    ^^^^^ J02008 repeated-on-lambda-parameter
    ) -> a + b;
}
