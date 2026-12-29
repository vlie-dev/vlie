//! verdict: javac 27.0.1.1 reject h=052c2aaa481e514f compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@13:17
// Mutually bounded wildcards share one capture number per `(owner, index, site)`
// even when pass-1 and finalized capture forms both appear in one diagnostic.
import java.util.function.BiConsumer;

class R<A extends Comparable<B>, B extends Comparable<A>> {
    void both(BiConsumer<A, B> f) {}
}

class Use {
    void m(R<?, ?> r) {
        r.both((x, y) -> {
            y = x;
            //~^ J08001 mutually-bounded-captures
        });
    }
}
