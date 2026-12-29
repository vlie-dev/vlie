//! tests: J25020 member-of-type-not-public
//! xlint: exports
//! verdict: javac 27.0.1.1 accept h=73d870d78bdfe857 compiler.warn.leaks.not.accessible(-,kindname.class)@20:12 compiler.warn.leaks.not.accessible(-,kindname.class)@22:12
// ===== file: m/module-info.java =====
module m {
    exports m.api;
}
// ===== file: m/m/api/Owner.java =====
package m.api;

class Owner {
    public static class Pub {}
}
// ===== file: m/m/api/Own.java =====
package m.api;

import m.api.Owner.Pub;

public class Own {
    public Pub imported() { return null; }
    //~^ J25020 member-of-type-not-public
    public Owner.Pub qualified() { return null; }
    //~^ J25020 member-of-type-not-public
}
