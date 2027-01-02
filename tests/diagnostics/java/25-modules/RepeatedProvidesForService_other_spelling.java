//! verdict: javac 27.0.1.1 reject h=410911d75221b8ca compiler.err.repeated.provides.for.service@13:14
// ===== file: m/p/S.java =====
package p; public interface S {}
// ===== file: m/q/A.java =====
package q; public class A implements p.S {}
// ===== file: m/q/B.java =====
package q; public class B implements p.S {}
// ===== file: m/module-info.java =====
import p.S;
module m {
    exports p;
    provides p.S with q.A;
    provides S with q.B;
    //~^ J25009 service-under-another-spelling
}
