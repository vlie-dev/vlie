//! tests: J08027 compatible-results
//! expect: none
//! verdict: javac 27.0.1.1 accept h=0d82fa9a35eeb74e
import java.util.function.IntSupplier;
import java.util.function.Supplier;

class Targets {
    static String name() {
        return "n";
    }

    static int size() {
        return 1;
    }

    Supplier<Object> widened = Targets::name;
    Runnable discarded = Targets::name;
    Supplier<Integer> boxed = Targets::size;
    IntSupplier primitive = Targets::size;
}
