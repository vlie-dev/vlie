//! tests: J08001 enclosing-arguments-in-body-class-signatures
//! varies: nested anonymous classes, constructor and method result
//! expect: none
//! verdict: javac 27.0.1.1 accept h=9531f8874085fa6a
import java.util.function.Supplier;

interface Factory<V> {
    Supplier<V> reader();
}

class Buffer<V> {
    interface Value<E> {
        E get();
    }

    class Walker {
        Value<V> advance() {
            return null;
        }
    }

    Factory<V> factory() {
        return new Factory<V>() {
            public Supplier<V> reader() {
                return new Supplier<V>() {
                    final Walker walker = new Walker();

                    public V get() {
                        return walker.advance().get();
                    }
                };
            }
        };
    }
}
