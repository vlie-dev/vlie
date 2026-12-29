//! tests: J11009 declared-pair
//! xlint: overloads
//! verdict: javac 27.0.1.1 accept h=77eddf52e41767f6 compiler.warn.potentially.ambiguous.overload@19:10 compiler.warn.potentially.ambiguous.overload@23:10 compiler.warn.potentially.ambiguous.overload@27:10 compiler.warn.potentially.ambiguous.overload@31:10 compiler.warn.potentially.ambiguous.overload@37:10
import java.util.function.Consumer;
import java.util.function.Function;
import java.util.function.IntConsumer;
import java.util.function.IntPredicate;

interface Sam {
    <T> void apply(T value);
}

interface Plain {
    void run(String value);
}

class Declared {
    void m(Consumer<String> c) {}
    void m(Function<String, Integer> f) {}
    //~^ J11009 declared-pair

    static void s(Consumer<String> c) {}
    void s(Function<String, Integer> f) {}
    //~^ J11009 declared-pair

    void p(IntConsumer c) {}
    void p(IntPredicate p) {}
    //~^ J11009 declared-pair

    void g(Sam s) {}
    void g(Plain p) {}
    //~^ J11009 declared-pair
}

interface Abstract {
    void m(Consumer<String> c);
    void m(Function<String, Integer> f);
    //~^ J11009 declared-pair
}
