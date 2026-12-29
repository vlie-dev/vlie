//! tests: J11009 variable-arity-not-padded
//! expect: none
//! xlint: overloads
//! verdict: javac 27.0.1.1 accept h=a3201452652776cd
import java.util.function.Consumer;
import java.util.function.Function;

class NotPadded {
    void none(Function<String, Integer>... f) {}
    void none() {}

    void longer(Consumer<String> c, String... s) {}
    void longer(Function<String, Integer> f) {}

    void longerFunctional(Consumer<String> c, Consumer<String>... s) {}
    void longerFunctional(Function<String, Integer> f) {}
}
