//! tests: J08042 fitting-return
//! expect: none
//! verdict: javac 27.0.1.1 accept h=7d8771914b7d0852
import java.util.function.IntSupplier;

class LambdaReturnLossyConversionValid {
    IntSupplier literal = () -> 42;
    IntSupplier cast(long n) {
        return () -> (int) n;
    }
}
