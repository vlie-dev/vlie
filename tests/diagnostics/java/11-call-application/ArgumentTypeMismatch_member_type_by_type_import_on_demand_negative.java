//! tests: J11003 member-type-by-type-import-on-demand
//! expect: none
//! verdict: javac 27.0.1.1 accept h=26f2d73fca6c9ba4
package app;

import java.util.concurrent.Flow.*;
import java.util.concurrent.atomic.AtomicReference;

interface Consumer<T> {
    void accept(T t);
}

// `Subscription` in each supertype clause is `Flow`'s member type, brought in
// by the on-demand import of the class `Flow` (JLS 7.5.2).
final class RequestMax implements Consumer<Subscription> {
    @Override
    public void accept(Subscription s) {
        s.request(Long.MAX_VALUE);
    }
}

final class Cancellable extends AtomicReference<Subscription> {
    void dispose() {
        Use.cancel(this);
    }
}

class Use {
    static void subscribe(Consumer<? super Subscription> onSubscribe) {}

    static boolean cancel(AtomicReference<Subscription> field) {
        return field.get() != null;
    }

    static void run() {
        subscribe(new RequestMax());
    }
}
