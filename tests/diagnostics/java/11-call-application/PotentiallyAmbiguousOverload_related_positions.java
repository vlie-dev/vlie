//! tests: J11009 related-positions
//! xlint: overloads
//! verdict: javac 27.0.1.1 accept h=1e1179500a1193ad compiler.warn.potentially.ambiguous.overload@11:10 compiler.warn.potentially.ambiguous.overload@15:10 compiler.warn.potentially.ambiguous.overload@19:10 compiler.warn.potentially.ambiguous.overload@23:10 compiler.warn.potentially.ambiguous.overload@27:10 compiler.warn.potentially.ambiguous.overload@31:14 compiler.warn.potentially.ambiguous.overload@40:10 compiler.warn.potentially.ambiguous.overload@44:10 compiler.warn.potentially.ambiguous.overload@48:10 compiler.warn.potentially.ambiguous.overload@52:10 compiler.warn.potentially.ambiguous.overload@60:10 compiler.warn.potentially.ambiguous.overload@64:10 compiler.warn.potentially.ambiguous.overload@68:10 compiler.warn.potentially.ambiguous.overload@77:10
import java.util.Collection;
import java.util.List;
import java.util.function.Consumer;
import java.util.function.Function;

class Related<U extends Number> {
    void same(String s, Consumer<String> c) {}
    void same(String s, Function<String, Integer> f) {}
    //~^ J11009 related-positions

    void sub(Object o, Consumer<String> c) {}
    void sub(String s, Function<String, Integer> f) {}
    //~^ J11009 related-positions

    void wide(int i, Consumer<String> c) {}
    void wide(long l, Function<String, Integer> f) {}
    //~^ J11009 related-positions

    <T extends String> void bound(T t, Consumer<String> c) {}
    void bound(String s, Function<String, Integer> f) {}
    //~^ J11009 related-positions

    void classVar(U u, Consumer<String> c) {}
    void classVar(Number n, Function<String, Integer> f) {}
    //~^ J11009 related-positions

    <T> void renamed(List<T> t, Consumer<String> c) {}
    <S> void renamed(List<S> s, Function<String, Integer> f) {}
    //~^ J11009 related-positions
}

// Condition: a type variable's bound is read with its arguments, so a class
// or method type variable bounded by a parameterized type is a subtype of it
// and of its supertypes.
class ParameterizedBound<W extends List<?>, S extends List<String>> {
    void wildcard(List<?> l, Consumer<String> c) {}
    void wildcard(W w, Function<String, Integer> f) {}
    //~^ J11009 related-positions

    void exact(List<String> l, Consumer<String> c) {}
    void exact(S s, Function<String, Integer> f) {}
    //~^ J11009 related-positions

    void supertype(Collection<?> c, Consumer<String> k) {}
    void supertype(S s, Function<String, Integer> f) {}
    //~^ J11009 related-positions

    <T extends List<?>> void method(T t, Consumer<String> c) {}
    void method(List<?> l, Function<String, Integer> f) {}
    //~^ J11009 related-positions
}

// Condition: a wildcard argument contains the argument it bounds, and a
// type variable's wildcard bound reaches the same wildcard (JLS 4.5.1).
class WildcardContainment<L extends List<? extends Number>> {
    void extendsArg(List<Number> l, Consumer<String> c) {}
    void extendsArg(List<? extends Number> l, Function<String, Integer> f) {}
    //~^ J11009 related-positions

    void superArg(List<Integer> l, Consumer<String> c) {}
    void superArg(List<? super Integer> l, Function<String, Integer> f) {}
    //~^ J11009 related-positions

    void bound(List<? extends Number> l, Consumer<String> c) {}
    void bound(L l, Function<String, Integer> f) {}
    //~^ J11009 related-positions
}

// Condition: a record's superclass is `java.lang.Record` (JLS 8.10).
record Point(int x) {}

class Records {
    void record(Record r, Consumer<String> c) {}
    void record(Point p, Function<String, Integer> f) {}
    //~^ J11009 related-positions
}
