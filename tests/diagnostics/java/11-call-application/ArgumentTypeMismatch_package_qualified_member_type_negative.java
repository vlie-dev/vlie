//! tests: J11003 package-qualified-member-type
//! expect: none
//! verdict: javac 27.0.1.1 accept h=e9e05d60ef674067
// ===== file: lib/Outer.java =====
package lib;

public class Outer {
    public interface Inner {}
}
// ===== file: app/Use.java =====
package app;

interface Consumer<T> {
    void accept(T t);
}

// Each supertype argument names a member type by its package, its top-level
// class and its own name (JLS 6.5.5.2).
final class RequestMax implements Consumer<java.util.concurrent.Flow.Subscription> {
    @Override
    public void accept(java.util.concurrent.Flow.Subscription s) {
        s.request(Long.MAX_VALUE);
    }
}

final class TakeInner implements Consumer<lib.Outer.Inner> {
    @Override
    public void accept(lib.Outer.Inner i) {}
}

class Use {
    static void subscribe(Consumer<? super java.util.concurrent.Flow.Subscription> onSubscribe) {}

    static void inner(Consumer<? super lib.Outer.Inner> onInner) {}

    static void run() {
        subscribe(new RequestMax());
        inner(new TakeInner());
    }
}
