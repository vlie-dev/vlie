//! tests: J21005 mutable-lambda-parameter
//! expect: none
//! verdict: javac 27.0.1.1 accept h=2c8d3071d642e353
import java.util.function.Function;
import java.util.function.IntUnaryOperator;

class Holder {
    IntUnaryOperator typed = (int a) -> {
        a = 1;
        a++;
        return a;
    };

    Function<Integer, Integer> inferredVar = (var a) -> {
        a = 1;
        a++;
        return a;
    };

    IntUnaryOperator untyped = a -> {
        a = 1;
        a++;
        return a;
    };
}
