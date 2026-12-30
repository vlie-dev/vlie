//! tests: J08011 array-constructor-reference
//! expect: none
//! verdict: javac 27.0.1.1 accept h=328cdcac6314c147
import java.util.function.IntFunction;

class Refs {
    IntFunction<int[]> make = int[]::new;
}
