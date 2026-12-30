//! tests: J11009 position-shapes
//! expect: none
//! xlint: overloads
//! verdict: javac 27.0.1.1 accept h=115244f270f4e633
import java.util.ArrayList;
import java.util.Collection;
import java.util.HashMap;
import java.util.List;
import java.util.Map;
import java.util.concurrent.Callable;
import java.util.function.BiConsumer;
import java.util.function.Consumer;
import java.util.function.Function;
import java.util.function.Supplier;

interface MyFn extends Function<String, Integer> {}

interface TwoAbstract {
    void a(String s);
    void b(String s);
}

interface PlainSam {
    void run(String s);
}

interface Overloaded {
    void on(String s);
    void on(Integer i);
}

class Shapes {
    void zero(Runnable r) {}
    void zero(Supplier<String> s) {}

    void zeroToo(Consumer<String> c, Runnable r) {}
    void zeroToo(Function<String, Integer> f, Callable<String> r) {}

    void arity(Consumer<String> c) {}
    void arity(BiConsumer<String, String> c) {}

    void subtype(Function<String, Integer> f) {}
    void subtype(MyFn f) {}

    void cancelled(String s, Consumer<String> c) {}
    void cancelled(Integer i, Function<String, Integer> f) {}

    void cancelledAfter(Consumer<String> c, String s) {}
    void cancelledAfter(Function<String, Integer> f, Integer i) {}

    void count(Consumer<String> c) {}
    void count(Function<String, Integer> f, int i) {}

    void array(Consumer<String>[] c) {}
    void array(Function<String, Integer>[] f) {}

    void varargsTail(Consumer<String> c, String... s) {}
    void varargsTail(Function<String, Integer> f, Integer... i) {}

    void notFunctional(TwoAbstract t) {}
    void notFunctional(PlainSam p) {}

    void overloadedSam(Overloaded o) {}
    void overloadedSam(PlainSam p) {}

    <F extends Function<String, Integer>> void typeVar(F f) {}
    void typeVar(Consumer<String> c) {}

    void boxing(int i, Consumer<String> c) {}
    void boxing(Integer i, Function<String, Integer> f) {}

    void chars(byte b, Consumer<String> c) {}
    void chars(char c, Function<String, Integer> f) {}

    <T> void typeParams(T t, Consumer<String> c) {}
    <T, U> void typeParams(T t, Function<String, Integer> f) {}

    <T> void bounds(T t, Consumer<String> c) {}
    <U extends Number> void bounds(U u, Function<String, Integer> f) {}

    <T> void unrelatedVar(T t, Consumer<String> c) {}
    void unrelatedVar(String s, Function<String, Integer> f) {}

    <T> void lists(List<T> t, Consumer<String> c) {}
    <T, U> void lists(List<T> t, Function<String, Integer> f) {}

    Shapes(Consumer<String> c) {}
    Shapes(Function<String, Integer> f) {}
}

// Condition: a wildcard argument of the subtype is captured, so it is
// contained by no invariant argument (JLS 4.5.1, 5.1.10), whether the type
// names it or a type variable's bound does.
class Containment<C extends Map<String, ? extends Number>,
        L extends List<? extends Number>, S extends List<? super Integer>> {
    void extendsArg(List<Number> l, Consumer<String> c) {}
    void extendsArg(ArrayList<? extends Number> l, Function<String, Integer> f) {}

    void superArg(Collection<Integer> l, Consumer<String> c) {}
    void superArg(ArrayList<? super Integer> l, Function<String, Integer> f) {}

    void secondArg(Map<String, Number> m, Consumer<String> c) {}
    void secondArg(HashMap<String, ? extends Number> m, Function<String, Integer> f) {}

    void unbounded(List<Object> l, Consumer<String> c) {}
    void unbounded(ArrayList<?> l, Function<String, Integer> f) {}

    void extendsBound(List<Number> l, Consumer<String> c) {}
    void extendsBound(L l, Function<String, Integer> f) {}

    void superBound(List<Integer> l, Consumer<String> c) {}
    void superBound(S s, Function<String, Integer> f) {}

    void mapBound(Map<String, Number> m, Consumer<String> c) {}
    void mapBound(C m, Function<String, Integer> f) {}

    <M extends List<? extends Number>> void methodBound(List<Number> l, Consumer<String> c) {}
    <M extends List<? extends Number>> void methodBound(M m, Function<String, Integer> f) {}
}
