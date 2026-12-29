//! tests: J23005 overriding-close
//! expect: none
//! verdict: javac 27.0.1.1 accept h=59fb528c0d99bf7f
// A method another superinterface overrides is not inherited (JLS 8.4.8,
// 9.4.1): `Client` extends `Closeable` and `LifeCycle`, whose default
// `close()` overrides `Closeable.close()` and throws nothing, so neither a
// resource's implicit `close()` nor a written one throws `IOException`.
import java.io.Closeable;

class Resources {
    interface LifeCycle<T extends LifeCycle<T>> extends Closeable, AutoCloseable {
        @Override
        default void close() { }
    }

    interface Client extends Closeable, LifeCycle<Client> { }

    interface Streaming extends Client { }

    static Streaming make() { return null; }

    void m() {
        try (Streaming s = make()) {
        }
        try (Client c = make()) {
        }
        make().close();
    }
}
