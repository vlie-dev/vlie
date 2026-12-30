//! tests: J25010 qualified-implementation-not-a-subtype
//! verdict: javac 27.0.1.1 reject h=4277a40319625bde compiler.err.service.implementation.must.be.subtype.of.service.interface@8:42
// ===== file: m/p/S.java =====
package p; public interface S {}
// ===== file: m/q/Impl.java =====
package q; public class Impl {}
// ===== file: m/module-info.java =====
module m { exports p; provides p.S with q.Impl; }
//~^ J25010 qualified-implementation-not-a-subtype
