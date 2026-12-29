//! verdict: javac 27.0.1.1 reject h=09ce084fcc577992 compiler.err.service.definition.is.enum@6:11
// ===== file: m/e/Mode.java =====
package e; public enum Mode { ON }
// ===== file: m/module-info.java =====
module m {
    uses e.Mode;
    //~^ J25028 enum-service
}
