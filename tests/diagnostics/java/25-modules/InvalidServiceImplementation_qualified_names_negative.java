//! tests: J25010 qualified-valid-provider
//! expect: none
//! verdict: javac 27.0.1.1 accept h=a71f53a8b4a85987
// ===== file: m/p/S.java =====
package p; public interface S {}
// ===== file: m/p/Base.java =====
package p; public abstract class Base<C> implements S {}
// ===== file: m/q/Impl.java =====
package q; public final class Impl extends p.Base<String> {}
// ===== file: m/q/Tool.java =====
package q;
public class Tool implements java.util.spi.ToolProvider {
    public String name() { return "tool"; }
    public int run(java.io.PrintWriter out, java.io.PrintWriter err, String... args) { return 0; }
}
// ===== file: m/module-info.java =====
module m {
    exports p;
    provides p.S with q.Impl;
    provides java.util.spi.ToolProvider with q.Tool;
}
