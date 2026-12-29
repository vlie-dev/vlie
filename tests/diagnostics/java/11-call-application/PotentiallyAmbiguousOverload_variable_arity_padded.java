//! tests: J11009 variable-arity-padded
//! xlint: overloads
//! verdict: javac 27.0.1.1 accept h=f68990707a44c12e compiler.warn.potentially.ambiguous.overload@9:10 compiler.warn.potentially.ambiguous.overload@13:10 compiler.warn.potentially.ambiguous.overload@17:10 compiler.warn.potentially.ambiguous.overload@21:10
import java.util.function.Consumer;
import java.util.function.Function;

class Padded {
    void one(Function<String, Integer>... f) {}
    void one(Consumer<String> a, Consumer<String> b) {}
    //~^ J11009 variable-arity-padded

    void three(Function<String, Integer>... f) {}
    void three(Consumer<String> a, Consumer<String> b, Consumer<String> c) {}
    //~^ J11009 variable-arity-padded

    void both(Consumer<String> c, Function<String, Integer>... f) {}
    void both(Function<String, Integer>... f) {}
    //~^ J11009 variable-arity-padded

    void lead(String s, Function<String, Integer>... f) {}
    void lead(String s, Consumer<String> a, Consumer<String> b) {}
    //~^ J11009 variable-arity-padded
}
