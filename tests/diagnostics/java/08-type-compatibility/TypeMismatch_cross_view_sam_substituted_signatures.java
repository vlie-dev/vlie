//! verdict: javac 27.0.1.1 reject h=5c94e17faaad189a compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@28:30
// ===== file: api/p/I.java =====
// MODULE: :api ->
package p;

import java.util.List;

public interface I<T> {
    void m(T t);
    void m(List<String> t);
}
// ===== file: api/p/J.java =====
// MODULE: :api ->
package p;

import java.util.List;

@FunctionalInterface
public interface J extends I<List<String>> {}
// ===== file: app/Use.java =====
// MODULE: :app -> :api
import p.J;

class Use {
    void m() {
        J j = x -> {
            String s = x.get(0);
            Integer i = x.get(0);
            //~^ J08001 cross-view-sam-substituted-signatures
        };
    }
}
