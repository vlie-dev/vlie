//! tests: J08009 void-expression-body-gives-its-call-no-target
//! expect: none
//! verdict: javac 27.0.1.1 accept h=a601d77e56c7e237
// A lambda's expression body for a `void` function type is a statement
// expression, whose value any type may be (JLS 15.27.3), so a generic call
// there takes no bound from `void`: `invoke`'s `T` is inferred from the
// inner lambda's `return null;` and `"x"`, and those lambdas return values
// (caffeine's `cache.invoke(key, (entry, arguments) -> { ...; return null; })`
// inside a `Consumer<Cache<K, V>>`).
import java.util.function.Consumer;

interface Proc<K, T> {
    T process(K key, Object... arguments);
}

interface Store<K> {
    <T> T invoke(K key, Proc<K, T> proc, Object... arguments);
}

class VoidExpressionBody {
    void m() {
        Consumer<Store<Integer>> block = store ->
            store.invoke(1, (key, arguments) -> {
                return null;
            });
        Consumer<Store<Integer>> expression = store -> store.invoke(1, (key, arguments) -> "x");
        Object cast = (Consumer<Store<String>>) store -> store.invoke("k", (key, arguments) -> {
            return key.length();
        });
    }
}
