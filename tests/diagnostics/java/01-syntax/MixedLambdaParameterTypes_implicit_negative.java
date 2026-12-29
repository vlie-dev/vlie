//! expect: none
//! verdict: javac 27.0.1.1 accept h=d4ad01202506a1e0
import java.util.function.BiFunction;
import java.util.function.Function;

class Foo {
    BiFunction<Integer, Integer, Integer> add = (x, y) -> x + y;
    Function<Integer, Integer> same = x -> x;
}
