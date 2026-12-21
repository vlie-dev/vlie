//! tests: J08011 array-constructor-reference
//! expect: none
//! verdict: javac 25.0.5 accept h=328cdcac6314c147
import java.util.function.IntFunction;

class Refs {
    IntFunction<int[]> make = int[]::new;
}
