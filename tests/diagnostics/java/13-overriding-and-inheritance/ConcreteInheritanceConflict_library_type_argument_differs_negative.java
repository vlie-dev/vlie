//! tests: J13010 library-type-argument-differs
//! expect: none
//! verdict: javac 27.0.1.1 accept h=255413c321ea98ae
import java.util.function.Consumer;

interface Counter {
    default void accept(Integer count) {}
}

abstract class Counting implements Consumer<String>, Counter {}
