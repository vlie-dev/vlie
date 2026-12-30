//! verdict: javac 27.0.1.1 reject h=2a1ba3e3d9fae846 compiler.err.service.implementation.doesnt.have.a.no.args.constructor@9:28
// ===== file: m/p/Codec.java =====
package p; public interface Codec {}
// ===== file: m/q/Sized.java =====
package q; public class Sized implements p.Codec { public Sized(int size) {} }
// ===== file: m/module-info.java =====
module m {
    exports p;
    provides p.Codec with q.Sized;
    //~^ J25030 constructors-all-take-parameters
}
