//! tests: J08001 method-reference-qualifier-bounds-its-receiver
//! expect: none
//! verdict: javac 27.0.1.1 accept h=c17d891e729c2844
// An unbound method reference whose qualifier is parameterized takes that
// type as its receiver, so `on(Box<String>::key)` infers `F` as `Box<String>`,
// not the raw `Box`. An exact one bounds a still unsolved receiver by its
// qualifier, so `pick(Name::length)` infers `F` as `Name`, not `Object`
// (JLS 15.13.1, 18.2.1, REQ-5788).
import java.util.function.Function;

class Box<K> {
    K key() {
        return null;
    }
}

final class Name {
    int length() {
        return 0;
    }
}

class Use {
    static <F> F pick(Function<? super F, ?> f) {
        return null;
    }

    static <F, T> Function<F, T> on(Function<? super F, ? extends T> f) {
        return null;
    }

    void use() {
        var g = on(Box<String>::key);
        Function<Box<String>, String> h = g;
        var b = pick(Box<String>::key);
        Box<String> c = b;
        var n = pick(Name::length);
        Name m = n;
        var t = on(Name::length);
        Function<Name, Integer> u = t;
    }
}
