//! tests: J08044 value-returned
//! expect: none
//! verdict: javac 25.0.5 accept h=418d7ee2984de776
import java.util.function.Supplier;

class LambdaMissingReturnValueValid {
    Supplier<Integer> s = () -> {
        return 1;
    };
}
