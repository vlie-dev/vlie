//! expect: none
//! verdict: javac 27.0.1.1 accept h=c099d9ee46f42cdb
import java.util.Collection;
import java.util.function.Consumer;

interface PersistentProperty<P extends PersistentProperty<P>> {}
class Registrar<P extends PersistentProperty<P>> {}

interface Conversion {
    static <P extends PersistentProperty<P>> Conversion simple(Consumer<Registrar<P>> config) {
        return null;
    }
    Conversion VALUE = simple(it -> {});
}

interface Operations {
    <T> T insert(T value, String name);
    <T> Collection<T> insert(Collection<? extends T> value, String name);
}

interface Mono<T> {}
interface Flux<T> {}

interface ReactiveOperations {
    <T> Mono<T> insert(T value, String name);
    <T> Flux<T> insert(Collection<? extends T> value, String name);
}

class Insert<T> {
    <S extends T> S insert(Operations ops, S entity) {
        return ops.insert(entity, "name");
    }
    <S extends T> Mono<S> insert(ReactiveOperations ops, S entity) {
        return ops.insert(entity, "name");
    }
}
