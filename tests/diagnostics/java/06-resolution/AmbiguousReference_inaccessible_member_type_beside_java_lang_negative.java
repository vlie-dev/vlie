//! tests: J06003 inaccessible-member-type-beside-java-lang
//! expect: none
//! verdict: javac 27.0.1.1 accept h=bf3d0a27cd911c7e
// ===== file: lib/Holder.java =====
package lib;

public class Holder {
    private interface Runnable {}
}
// ===== file: app/Use.java =====
package app;

import lib.Holder.*;

// The on-demand import brings in only the accessible member types of
// `Holder` (JLS 6.6.1, 7.5.2), none named `Runnable`, so the name is
// `java.lang.Runnable` alone and no use of it is ambiguous.
class C implements Runnable {
    public void run() {}
}

class Use {
    static java.lang.Runnable up() {
        return new C();
    }
}
