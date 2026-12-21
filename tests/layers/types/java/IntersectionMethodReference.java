interface A {}
interface B<R> { R read(); }
interface Box<K extends A & B<String>> { K get(); }

class IntersectionMethodReference {
    <T extends A & B<String>> String read(T t, Box<?> box) {
        var value = box.get();
        java.util.function.Function<T, String> unbound = T::read;
        java.util.function.Supplier<String> bound = t::read;
        java.util.function.Supplier<String> projected = value::read;
        return unbound.apply(t) + bound.get() + projected.get();
    }
}
