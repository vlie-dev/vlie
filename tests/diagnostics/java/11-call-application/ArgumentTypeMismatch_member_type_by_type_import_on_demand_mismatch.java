//! tests: J11003 member-type-by-type-import-on-demand-mismatch
//! verdict: javac 27.0.1.1 reject h=cf6531114b0e3989 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@24:16
package app;

import java.util.concurrent.Flow.*;

interface Consumer<T> {
    void accept(T t);
}

// `Subscription` resolves to `Flow`'s member type, so the class is a
// `Consumer<Subscription>` and no `Consumer<? super String>`.
final class RequestMax implements Consumer<Subscription> {
    @Override
    public void accept(Subscription s) {
        s.request(Long.MAX_VALUE);
    }
}

class Use {
    static void accept(Consumer<? super String> onNext) {}

    static void run() {
        accept(new RequestMax());
            // ^ J11003 member-type-by-type-import-on-demand-mismatch
    }
}
