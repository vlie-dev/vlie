//! release: 25
//! tests: J15017 inside-deprecated-declaration
//! expect: none
//! xlint: deprecation
//! verdict: javac 25.0.5 accept h=d5b060c7affbaca8
import java.util.function.BiFunction;

class Holder {
    @Deprecated
    void annotatedMethod() {
        BiFunction<Integer, Integer, Integer> typed = (@Deprecated Integer a, @Deprecated Integer b) -> a + b;
        BiFunction<Integer, Integer, Integer> inferred = (@Deprecated var a, @Deprecated var b) -> a + b;
    }

    @Deprecated
    static class Old {
        BiFunction<Integer, Integer, Integer> typed = (@Deprecated Integer a, @Deprecated Integer b) -> a + b;
        BiFunction<Integer, Integer, Integer> inferred = (@Deprecated var a, @Deprecated var b) -> a + b;
    }
}
