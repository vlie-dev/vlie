//! tests: J10002 lambda-returning-lambda-bounds-nothing
//! expect: none
//! verdict: javac 27.0.1.1 accept h=41f9938b21f8e2f5
import java.util.function.Supplier;

// spring's `GenericApplicationContextTests`: `() -> () -> { throw ...; }`
// for a `Supplier<T>`, the inner lambda a result with no target while `T`
// is still a variable, bounds nothing, so `T` is the class literal's
// `SmartInitializingSingleton` (JLS 15.12.2.2, 18.2.1).
interface Customizer {
    void customize(Object definition);
}

interface SmartInitializingSingleton {
    void afterSingletonsInstantiated();
}

class Context {
    <T> void registerBean(String name, Class<T> beanClass, Object... args) {}

    <T> void registerBean(String name, Class<T> beanClass, Supplier<T> supplier, Customizer... customizers) {}

    static <T> T make(Supplier<T> supplier) {
        return supplier.get();
    }
}

class Use {
    void m(Context context) {
        context.registerBean("int", SmartInitializingSingleton.class, () -> () -> {
            throw new IllegalStateException("expected");
        });
        Runnable task = Context.make(() -> () -> {});
    }
}
