//! verdict: javac 27.0.1.1 reject h=d3a2eaf277b1bf14 compiler.err.duplicate.uses@9:5
// ===== file: m/p/S.java =====
package p; public interface S {}
// ===== file: m/module-info.java =====
import p.S;
module m {
    exports p;
    uses S;
    uses p.S;
    //~^ J25008 service-under-another-spelling
}
