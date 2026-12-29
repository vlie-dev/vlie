//! tests: J25020 direct-supertype-or-accessible-qualifier
//! expect: none
//! xlint: exports
//! verdict: javac 27.0.1.1 accept h=d92b4bbff833cf85
// ===== file: m/module-info.java =====
module m {
    exports m.api;
}
// ===== file: m/m/api/Base.java =====
package m.api;

class Base {}
// ===== file: m/m/api/Contract.java =====
package m.api;

interface Contract {}
// ===== file: m/m/api/Own.java =====
package m.api;

public class Own extends Base implements Contract {
    public Own.Pk qualified() { return null; }
    protected Prot prot() { return null; }
    public Shown shown() { return null; }
    static class Pk {}
    protected static class Prot {}
    public interface Api {
        class Shown {}
    }
    public static class Shown extends Api.Shown {}
}
