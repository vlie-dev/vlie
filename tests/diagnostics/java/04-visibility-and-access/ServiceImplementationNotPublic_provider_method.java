//! verdict: javac 27.0.1.1 reject h=7bc664dcbd57ee26 compiler.err.not.def.public@9:24
// ===== file: m/p/S.java =====
package p; public interface S {}
// ===== file: m/q/Factory.java =====
package q; class Factory { public static p.S provider() { return null; } }
// ===== file: m/module-info.java =====
module m {
    exports p;
    provides p.S with q.Factory;
    //~^ J04008 package-private-class-with-provider-method
}
