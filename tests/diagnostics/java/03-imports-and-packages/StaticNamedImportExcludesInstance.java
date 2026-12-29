//! verdict: javac 27.0.1.1 reject h=c5f78304c68c4345 compiler.err.cant.resolve.location(compiler.misc.location,kindname.static)@12:1 compiler.err.cant.apply.symbol(compiler.misc.arg.length.mismatch,kindname.method)@15:28
// ===== file: p/Util.java =====
package p;
public class Util {
    public static int f(int x) { return x; }
    public int f() { return 0; }
    public int g() { return 0; }
}
// ===== file: q/Use.java =====
package q;
import static p.Util.f;
import static p.Util.g; //~ J03001 instance-only-member
class Use {
    int valid() { return f(1); }
    int invalid() { return f(); } //~ J11001 instance-overload-not-imported
}
