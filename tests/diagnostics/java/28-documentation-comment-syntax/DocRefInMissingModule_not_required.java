//! tests: J28033 module-not-resolved
//! options: -Xdoclint:reference
//! verdict: javac 27.0.1.1 accept h=028a4df6d0ac0e5e compiler.warn.dc.ref.in.missing.module@6:18 compiler.warn.dc.ref.in.missing.module@7:11

// ===== file: m/module-info.java =====
/** Holds {@link java.sql/} and
 * {@link java.sql/java.sql.Connection}.
 */
//~^^^ J28033 module-not-resolved
//~^^^ J28033 module-not-resolved
module m { requires java.logging; }
