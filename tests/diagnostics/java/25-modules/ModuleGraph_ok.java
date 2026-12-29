//! expect: none
//! verdict: javac 25.0.5 accept h=52ed8b7776112f94
// ===== file: a/module-info.java =====
module a { exports p; }
// ===== file: a/p/Svc.java =====
package p; public interface Svc {}
// ===== file: b/q/Impl.java =====
package q; public class Impl implements p.Svc {}
// ===== file: b/module-info.java =====
module b { requires a; provides p.Svc with q.Impl; }
