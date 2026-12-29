//! tests: J11003 generic-method-concrete-parameter-accepts
//! expect: none
//! verdict: javac 27.0.1.1 accept h=29f5a28a6c724c13
import java.util.Collections;
import java.util.List;
import java.util.function.Function;

class Lookup {
    <X extends Number> List<X> byName(String name) {
        return null;
    }

    <T> void put(T value, List<String> keys) {
    }

    <T, R> R apply(Function<T, R> f, T value, CharSequence label) {
        return f.apply(value);
    }

    <T> void all(T first, String... rest) {
    }

    void run(StringBuilder label) {
        List<Integer> ints = this.byName("ints");
        put(1, Collections.emptyList());
        put("v", List.of());
        String s = apply(x -> x + "!", 3, label);
        all(1);
        all(1, "a", "b");
        all(1, new String[] {"a"});
    }
}
