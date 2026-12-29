//! verdict: javac 27.0.1.1 reject h=abf0203afd312841 compiler.err.prob.found.req(compiler.misc.no.suitable.functional.intf.inst,-)@12:17
// ===== file: classpath/api/p/Sink.java =====
package p;

public interface Sink<X extends Number> {
    void take(X x);
}
// ===== file: Use.java =====
import p.Sink;

class Use {
    Sink<?> s = (String x) -> {};
//              ^ J08028 binary-bounded-sam
}
