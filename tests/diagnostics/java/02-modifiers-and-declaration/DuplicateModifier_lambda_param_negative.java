//! tests: J02008 single-final-on-lambda-parameter
//! expect: none
//! verdict: javac 25.0.5 accept h=ab6b5534eb20c653
import java.util.function.BiFunction;

class Holder {
    BiFunction<Integer, Integer, Integer> typed = (final Integer a, final Integer b) -> a + b;
    BiFunction<Integer, Integer, Integer> inferred = (final var a, final var b) -> a + b;
}
