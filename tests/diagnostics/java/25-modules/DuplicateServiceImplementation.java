//! verdict: javac 27.0.1.1 reject h=f627529815078f11 compiler.err.duplicate.provides@9:38
// ===== file: m/p/Service.java =====
package p; public interface Service {}
// ===== file: m/q/Impl.java =====
package q; public class Impl implements p.Service {}
// ===== file: m/module-info.java =====
module m {
    exports p;
    provides p.Service with q.Impl, q.Impl;
    //~^ J25025 implementation-twice
}
