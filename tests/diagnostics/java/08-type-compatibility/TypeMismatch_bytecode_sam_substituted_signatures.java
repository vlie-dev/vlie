//! verdict: javac 27.0.1.1 reject h=6c7ebdb047e6ed9a compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@26:34
// ===== file: classpath/api/p/I.java =====
package p;

import java.util.Map;

public interface I<T> {
    void m(T t);
    void m(Map.Entry<String, Integer> t);
}
// ===== file: classpath/api/p/J.java =====
package p;

import java.util.Map;

@FunctionalInterface
public interface J extends I<Map.Entry<String, Integer>> {}
// ===== file: Use.java =====
import p.J;

class Use {
    void m() {
        J j = x -> {
            String key = x.getKey();
            Integer i = x.getValue();
            String s = x.getValue();
            //~^ J08001 bytecode-sam-substituted-signatures
        };
    }
}
