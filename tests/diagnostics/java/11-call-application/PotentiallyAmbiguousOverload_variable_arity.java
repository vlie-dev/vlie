//! tests: J11009 variable-arity-component
//! xlint: overloads
//! verdict: javac 27.0.1.1 accept h=8b821123cd87ea1a compiler.warn.potentially.ambiguous.overload@9:10 compiler.warn.potentially.ambiguous.overload@13:10 compiler.warn.potentially.ambiguous.overload@17:10
import java.util.function.Consumer;
import java.util.function.Function;

class Varargs {
    void m(Consumer<String>... c) {}
    void m(Function<String, Integer>... f) {}
    //~^ J11009 variable-arity-component

    void n(Consumer<String> c) {}
    void n(Function<String, Integer>... f) {}
    //~^ J11009 variable-arity-component

    void d(Consumer<String> c, int... xs) {}
    void d(Function<String, Integer> f, long... xs) {}
    //~^ J11009 variable-arity-component
}
