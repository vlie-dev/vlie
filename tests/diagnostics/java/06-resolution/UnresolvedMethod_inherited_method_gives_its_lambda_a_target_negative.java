//! tests: J06005 inherited-method-gives-its-lambda-a-target
//! expect: none
//! verdict: javac 27.0.1.1 accept h=94f25a831a631c38
// `Loading` declares no `invoke`, so the method `loading.invoke(...)` names
// is the one it inherits from `Proxy`, whose parameter is the lambda's
// target; the lambda's result solves `T` as `Boolean`, and `check` of it
// picks its `Boolean` overload, as caffeine's
// `assertThat(fixture.jcacheLoading().invoke(KEY_1, (entry, args) ->
// entry.exists())).isFalse()` does with Truth.
import java.math.BigDecimal;

interface Entry<K, V> {
    boolean exists();
}

interface Processor<K, V, T> {
    T process(Entry<K, V> entry, Object... arguments);
}

class Proxy<K, V> {
    public <T> T invoke(K key, Processor<K, V, T> processor, Object... arguments) {
        return null;
    }
}

final class Loading<K, V> extends Proxy<K, V> {}

class Subject {}

final class BooleanSubject extends Subject {
    void isFalse() {}
}

class Probe {
    static Subject check(BigDecimal actual) {
        return new Subject();
    }

    static BooleanSubject check(Boolean actual) {
        return new BooleanSubject();
    }

    void use(Loading<Integer, Integer> loading) {
        var result = loading.invoke(1, (entry, args) -> entry.exists());
        check(result).isFalse();
    }
}
