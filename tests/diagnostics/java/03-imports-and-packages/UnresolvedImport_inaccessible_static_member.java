//! tests: J03001 inaccessible-static-member
//! verdict: javac 27.0.1.1 reject h=8183596215152dc7 compiler.err.cant.resolve.location(compiler.misc.location,kindname.static)@24:1 compiler.err.cant.resolve.location(compiler.misc.location,kindname.static)@25:1 compiler.err.cant.resolve.location(compiler.misc.location,kindname.variable)@41:16 compiler.err.cant.resolve.location(compiler.misc.location,kindname.variable)@42:19
// ===== file: a/Owner.java =====
package a;

public class Owner {
    static int hidden;
    protected static int inherited;

    static void overloaded(int x) {}

    public static void overloaded(String s) {}
}
// ===== file: a/More.java =====
package a;

public class More {
    static int starred;
}
// ===== file: b/User.java =====
package b;

import static a.More.*;
import static a.Owner.hidden; //~ J03001 inaccessible-static-member
import static a.Owner.inherited; //~ J03001 inaccessible-static-member
import static a.Owner.overloaded;

// A static import binds the members that every class of its package can use
// (JLS 7.5.3, 7.5.4), and javac finds no other, even where a class inherits
// it. A name none of them binds is unresolved where it is used.
class User extends a.Owner {
    int f() {
        overloaded("");
        return inherited;
    }
}

class Stranger {
    int f() {
        overloaded("");
        return hidden //~ J06004
                + starred; //~ J06004
    }
}
