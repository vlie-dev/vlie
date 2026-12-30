//! tests: J11003 object-member-reference-on-an-unbounded-variable
//! expect: none
//! verdict: javac 27.0.1.1 accept h=5d44c93ac7d5e99b
// A type variable that declares no bound has the bound `Object` (JLS 4.4), so
// the second, unbound search of a reference to an instance method of
// `Object` runs for it (JLS 15.13.1) and finds the method on a `T` receiver.
import java.util.Collection;
import java.util.List;
import java.util.function.Function;
import java.util.stream.Collectors;

class Members {
    static <T> String joined(Collection<T> items) {
        return items.stream().map(Object::toString).collect(Collectors.joining(", "));
    }

    <T> List<? extends Class<?>> classes(List<T> items) {
        return items.stream().map(Object::getClass).toList();
    }

    <T, S extends T> List<Integer> throughAnotherVariable(List<S> items) {
        return items.stream().map(Object::hashCode).toList();
    }

    <T extends Runnable> List<String> throughAnInterface(List<T> items) {
        return items.stream().map(Object::toString).toList();
    }
}

class Hash<A> {
    private final Function<A, Integer> function;

    private Hash(Function<A, Integer> function) {
        this.function = function;
    }

    static <A> Hash<A> hash(Function<A, Integer> function) {
        return new Hash<>(function);
    }

    static <A> Hash<A> anyHash() {
        return hash(Object::hashCode);
    }

    List<String> names(List<A> items) {
        return items.stream().map(Object::toString).toList();
    }
}
