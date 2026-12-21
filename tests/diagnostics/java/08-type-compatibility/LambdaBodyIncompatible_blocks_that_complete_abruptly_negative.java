//! tests: J08009 blocks-that-complete-abruptly
//! expect: none
//! verdict: javac 25.0.5 accept h=d45048c23d2e4b4a
import java.util.function.Supplier;

class Lambdas {
    void run(boolean c) {
        Supplier<String> thrown = () -> {
            throw new IllegalStateException();
        };
        Supplier<String> looped = () -> {
            while (true) { }
        };
        Supplier<String> branched = () -> {
            if (c) {
                return "a";
            }
            return "b";
        };
    }
}
