//! expect: none
//! verdict: javac 27.0.1.1 reject h=23cc44d4fd8c8163 compiler.err.not.in.module.on.module.source.path@6:1 compiler.err.not.in.module.on.module.source.path@8:1
// ===== file: a/module-info.java =====
module a { exports p; }
// ===== file: p/Svc.java =====
package p; public interface Svc {}
// ===== file: p/Impl.java =====
package p; public class Impl implements Svc {}
// ===== file: b/module-info.java =====
module b { requires a; provides p.Svc with p.Impl; }
