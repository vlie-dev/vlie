//! tests: J28023 module-alone-not-resolved
//! options: -Xdoclint:reference
//! verdict: javac 27.0.1.1 reject h=233348b8e67765a7 compiler.err.dc.ref.not.found@6:18

// ===== file: m/module-info.java =====
/** Holds {@link java.logging}. */
//~^ J28023 module-alone-not-resolved
module m {}
