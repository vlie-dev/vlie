//! verdict: javac 27.0.1.1 reject h=042c50d3486c444a compiler.err.not.def.public@9:28
// ===== file: m/p/Codec.java =====
package p; public interface Codec {}
// ===== file: m/q/Local.java =====
package q; class Local implements p.Codec { public Local() {} }
// ===== file: m/module-info.java =====
module m {
    exports p;
    provides p.Codec with q.Local;
    //~^ J04008 package-private-implementation
}
