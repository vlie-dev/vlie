//! tests: J11009 one-abstract-by-signature
//! xlint: overloads
//! verdict: javac 27.0.1.1 accept h=71cf79aaeba034c7 compiler.warn.potentially.ambiguous.overload@36:10 compiler.warn.potentially.ambiguous.overload@40:10 compiler.warn.potentially.ambiguous.overload@44:10 compiler.warn.potentially.ambiguous.overload@48:10 compiler.warn.potentially.ambiguous.overload@52:10
import java.util.List;
import java.util.function.Consumer;
import java.util.function.Function;

interface SameSignature extends Consumer<String> {
    void accept(String s);
}

interface RawRedeclared extends Consumer {
    void accept(Object o);
}

interface Lists<T> {
    void take(List<T> l);
}

interface ErasedOverride extends Lists<String> {
    void take(List l);
}

interface DefaultCovers extends Consumer<String> {
    default void accept(String s) {}

    void other(Integer i);
}

interface ObjectSignature {
    boolean equals(String s);
}

class Signatures {
    void same(SameSignature s) {}
    void same(Function<String, Integer> f) {}
    //~^ J11009 one-abstract-by-signature

    void raw(RawRedeclared s) {}
    void raw(Function<String, Integer> f) {}
    //~^ J11009 one-abstract-by-signature

    void erased(ErasedOverride s) {}
    void erased(Function<String, Integer> f) {}
    //~^ J11009 one-abstract-by-signature

    void covered(DefaultCovers s) {}
    void covered(Function<String, Integer> f) {}
    //~^ J11009 one-abstract-by-signature

    void equalsArg(ObjectSignature s) {}
    void equalsArg(Consumer<String> c) {}
    //~^ J11009 one-abstract-by-signature
}
