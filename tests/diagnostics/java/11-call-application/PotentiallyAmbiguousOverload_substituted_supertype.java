//! tests: J11009 substituted-supertype
//! xlint: overloads
//! verdict: javac 27.0.1.1 accept h=7441324f7d4177c9 compiler.warn.potentially.ambiguous.overload@12:1 compiler.warn.potentially.ambiguous.overload@20:10
import java.util.function.Consumer;
import java.util.function.Function;

class Box<T> {
    void m(Consumer<String> c) {}
    void m(T t) {}
}

class Filled extends Box<Function<String, Integer>> {}
//~^ J11009 substituted-supertype

class Keyed<K> {
    void k(K key, Consumer<String> c) {}
}

class StringKeyed extends Keyed<String> {
    void k(String key, Function<String, Integer> f) {}
    //~^ J11009 substituted-supertype
}
