//! tests: J06004 undeclared-name
//! varies: `import static p.Base.*` imports no instance field
//! verdict: javac 27.0.1.1 reject h=119bba80bce2ddec compiler.err.cant.resolve.location(compiler.misc.location,kindname.variable)@18:17
// ===== file: p/Base.java =====
package p;

public class Base {
    public int size;
    public static int COUNT = 1;
}
// ===== file: q/Use.java =====
package q;

import static p.Base.*;

class Use {
    void f() {
        int x = size;
        //~^ J06004 undeclared-name
        int y = COUNT;
    }
}
