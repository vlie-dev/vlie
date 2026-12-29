//! tests: J01001 lambda-parameters-before-arrow
//! expect: none
//! verdict: javac 27.0.1.1 accept h=ea3ba2c08019273d
import java.util.function.BiFunction;
import java.util.function.IntUnaryOperator;
class Foo {
    Runnable r = () -> {};
    IntUnaryOperator f = (x) -> x + 1;
    BiFunction<Integer, Integer, Integer> g = (a, b) -> a + b;
    BiFunction<Integer, Integer, Integer> h = (Integer a, Integer b) -> a * b;
    int v = (1) + 2;
    Object o = (Runnable) () -> {};
}
