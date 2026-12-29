//! tests: J10002 callback-target-not-taken-from-the-first-overload
//! expect: none
//! verdict: javac 27.0.1.1 accept h=d094c1609f439f4c
// Two generic overloads of the same arity take `Consumer<Builder<T>>`, each
// with its own `T`. The implicitly typed lambda isn't pertinent to
// applicability, so no candidate's parameter types it before selection: the
// `Class<T>` overload is chosen and its `T` is `Deprecated`, whichever overload
// is declared first (micronaut's `InjectableElement`, spring's
// `GenericBeanRegistrar`).
import java.lang.annotation.Annotation;
import java.util.function.Consumer;
import java.util.function.Function;
import java.util.function.Supplier;

class CallbackTargetNotFromFirstOverload {
    static class Builder<T extends Annotation> {
        Builder<T> member(String name, String value) {
            return this;
        }

        Builder<T> member(String name, boolean value) {
            return this;
        }
    }

    interface Element {
        <T extends Annotation> Element annotate(String type, Consumer<Builder<T>> consumer);

        <T extends Annotation> Element annotate(Class<T> type, Consumer<Builder<T>> consumer);
    }

    void annotate(Element element, String path) {
        element.annotate(Deprecated.class, builder -> builder.member("name", path));
        element.annotate(Deprecated.class, (builder) -> builder.member("name", false));
    }

    abstract static class TypeReference<T> {}

    interface Context {}

    interface Spec<T> {
        Spec<T> supplier(Function<Context, T> supplier);
    }

    interface Registry {
        <T> void registerBean(String name, Class<T> beanClass, Consumer<Spec<T>> customizer);

        <T> void registerBean(String name, TypeReference<T> beanType, Consumer<Spec<T>> customizer);
    }

    record Foo() {}

    void register(Registry registry) {
        registry.registerBean("fooSupplier", new TypeReference<Supplier<Foo>>() {}, spec ->
                spec.supplier(context -> (Supplier<Foo>) Foo::new));
    }
}
