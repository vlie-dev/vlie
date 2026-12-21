//! tests: J13010 library-type-argument-differs
//! expect: none
//! verdict: javac 25.0.5 accept h=255413c321ea98ae
import java.util.function.Consumer;

interface Counter {
    default void accept(Integer count) {}
}

abstract class Counting implements Consumer<String>, Counter {}
