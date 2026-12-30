//! tests: J08034 reference-fits-a-candidate
//! expect: none
//! verdict: javac 27.0.1.1 accept h=ab591c432bd0aafa
import java.util.Arrays;
import java.util.Iterator;
import java.util.List;
import java.util.Map;
import java.util.function.BiFunction;
import java.util.function.Function;
import java.util.function.Supplier;

class References {
    interface Sink<X> {
        void accept(X x);
    }

    interface Action {
        void run() throws Exception;
    }

    void g(String s) { }
    void g(Integer i, String s) { }
    void g(String s, Integer i) { }

    static int many(Object... values) {
        return values.length;
    }

    void plain(Sink<String> sink) { }
    void length(Function<String, Integer> f) { }
    void join(BiFunction<String, String, String> f) { }
    void make(Supplier<StringBuilder> s) { }
    void count(Function<Object, Integer> f) { }
    void list(Supplier<List<String>> s) { }
    void act(Action action) { }

    void test(Map<String, Integer> map, Iterator<String> iterator) {
        plain(this::g);
        length(String::length);
        join(String::concat);
        make(StringBuilder::new);
        count(References::many);
        list(Arrays::asList);
        act(iterator::next);
        Object[] entries = map.entrySet().stream().toArray(Map.Entry<?, ?>[]::new);
        Object[] copied = map.entrySet().toArray(Map.Entry<?, ?>[]::new);
    }
}
