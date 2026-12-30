//! tests: J25020 type-not-public
//! xlint: exports
//! verdict: javac 27.0.1.1 accept h=b6ac36c8ae5b7f5a compiler.warn.leaks.not.accessible(-,kindname.class)@16:12 compiler.warn.leaks.not.accessible(-,kindname.class)@18:15 compiler.warn.leaks.not.accessible(-,kindname.class)@20:22
// ===== file: m/module-info.java =====
module m {
    exports m.api;
}
// ===== file: m/m/api/Hidden.java =====
package m.api;

class Hidden {}
// ===== file: m/m/api/Api.java =====
package m.api;

public class Api {
    public Hidden hidden() { return null; }
    //~^ J25020 type-not-public
    protected Holder holder;
    //~^ J25020 type-not-public
    public void take(Secret secret) {}
    //~^ J25020 type-not-public
    static class Holder {}
    private static class Secret {}
}
