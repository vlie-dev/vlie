//! tests: J30002 deprecated-class-imported-by-name
//! expect: none
//! xlint: deprecation
//! verdict: javac 27.0.1.1 accept h=8ff5ebb8b9b077cf
// ===== file: p/Dep.java =====
package p;

@Deprecated
public class Dep {
}
// ===== file: p/Plain.java =====
package p;

public class Plain {
    @Deprecated
    public static class Old {}

    public static void f() {}
}
// ===== file: Use.java =====
import p.Dep;
import p.Plain.Old;
import static p.Plain.f;

@SuppressWarnings("deprecation")
class Use {
    Dep d;
    Old o;

    void run() {
        f();
    }
}
