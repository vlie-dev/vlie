//! verdict: javac 27.0.1.1 reject h=de7266bb707f1a85 compiler.err.repeated.provides.for.service@9:56
// ===== file: m/p/S.java =====
package p; public interface S {}
// ===== file: m/p/A.java =====
package p; public class A implements S {}
// ===== file: m/p/B.java =====
package p; public class B implements S {}
// ===== file: m/module-info.java =====
module m { exports p; provides p.S with p.A; provides p.S with p.B; }
                                          // ^^^^^^^^^^^^^^^^^^^^^^ J25009 two-provides-one-service
