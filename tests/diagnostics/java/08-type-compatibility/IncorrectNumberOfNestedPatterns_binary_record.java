//! verdict: javac 27.0.1.1 reject h=709ac503f0b8874f compiler.err.incorrect.number.of.nested.patterns@11:29
// ===== file: classpath/api/p/Pair.java =====
package p;

public record Pair(int a, int b) {}
// ===== file: Use.java =====
import p.Pair;

class Use {
    boolean f(Object o) {
        return o instanceof Pair(var x);
//                          ^ J08018 binary-record
    }
}
