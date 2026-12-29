//! tests: J08010 constructor-argument-inherits-no-target
//! expect: none
//! verdict: javac 27.0.1.1 accept h=cf805a538cad5e29
import java.util.function.Function;

abstract class Deserializer<T> {
    abstract T deserialize(String text, int position);
}

class Scalar<T> extends Deserializer<T> {
    Scalar(Class<T> type, Function<String, T> function) {}

    T deserialize(String text, int position) { return null; }
}

class Module {
    <T> Module add(Class<T> type, Deserializer<? extends T> deserializer) { return this; }

    static class Bar {
        static Bar of(String value) { return new Bar(); }
    }

    static void use(Module module) {
        module.add(Bar.class, new Scalar<>(Bar.class, Bar::of));
    }
}
