//! tests: J15017 deprecated-annotation-not-java-lang-deprecated
//! expect: none
//! xlint: deprecation
//! verdict: javac 25.0.5 accept h=43c7806bb022bfa3
import java.util.function.Function;

class Holder {
    @interface Deprecated {}

    Function<Integer, Integer> typed = (@Deprecated Integer a) -> a;
    Function<Integer, Integer> inferred = (@Deprecated var b) -> b;
}
