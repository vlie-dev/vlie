//! tests: J11006 type-import-on-demand-ignores-static-methods
//! expect: none
//! verdict: javac 27.0.1.1 accept h=37059865f5ba5e8f
// ===== file: p/Base.java =====
package p;

public class Base {
    public static void never() {}
}
// ===== file: p/Sub.java =====
package p;

public class Sub extends Base {
    public static class Inner {}
}
// ===== file: q/Util.java =====
package q;

public class Util {
    public static void never() {}
}
// ===== file: Use.java =====
import p.Sub.*;
import static q.Util.*;

class Use {
    void run() {
        never();
        Inner inner = new Inner();
    }
}
