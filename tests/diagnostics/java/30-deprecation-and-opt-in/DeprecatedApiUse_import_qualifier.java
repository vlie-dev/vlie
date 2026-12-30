//! tests: J30002 deprecated-class-in-import-qualifier
//! tests: J30001 class-for-removal-in-import-qualifier
//! xlint: deprecation
//! verdict: javac 27.0.1.1 accept h=65c6c33cb914317d compiler.warn.has.been.deprecated@38:16 compiler.warn.has.been.deprecated@40:16 compiler.warn.has.been.deprecated@42:9 compiler.warn.has.been.deprecated.for.removal@44:16 compiler.warn.has.been.deprecated@46:16
// javac checks an import's qualifier while it enters the compilation, when
// it knows a source class's deprecation from its doc comment's tag and
// from `@Deprecated` only once the class's file came first. `Dep` and
// `Gone` carry the tag, so their uses are reported whatever the order;
// `Annotated` carries `@Deprecated` alone, which javac reports here
// because its file comes first, and Vlie, not knowing a build's file
// order, doesn't (SPC-1830).
// ===== file: p/Dep.java =====
package p;

/** @deprecated use another */
@Deprecated
public class Dep {
    public static void f() {}
    public static int V = 1;
    public static class Inner {}
}
// ===== file: p/Gone.java =====
package p;

/** @deprecated use another */
@Deprecated(forRemoval = true)
public class Gone {
    public static void g() {}
}
// ===== file: p/Annotated.java =====
package p;

@Deprecated
public class Annotated {
    public static void h() {}
}
// ===== file: Use.java =====
import static p.Dep.f;
//~^ J30002 deprecated-class-in-import-qualifier
import static p.Dep.*;
//~^ J30002 deprecated-class-in-import-qualifier
import p.Dep.Inner;
//~^ J30002 deprecated-class-in-import-qualifier
import static p.Gone.g;
//~^ J30001 class-for-removal-in-import-qualifier
import static p.Annotated.h;

class Use {
    void run() {
        f();
        g();
        h();
        int v = V;
        Object o = new Inner();
    }
}
