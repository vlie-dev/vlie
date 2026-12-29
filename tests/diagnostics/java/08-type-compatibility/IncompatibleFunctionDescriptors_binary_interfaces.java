//! verdict: javac 27.0.1.1 reject h=518870a290354cbd compiler.err.types.incompatible(compiler.misc.incompatible.diff.ret,-)@19:16 compiler.err.prob.found.req(compiler.misc.incompatible.descs.in.functional.intf,-)@19:24
// ===== file: classpath/api/p/A.java =====
package p;

public interface A {
    Integer get();
}
// ===== file: classpath/api/p/B.java =====
package p;

public interface B {
    String get();
}
// ===== file: Use.java =====
import p.A;
import p.B;

class Use {
    Object o = (A & B) () -> null;
//              ^ J13027
//                     ^ J08023 binary-interfaces
}
