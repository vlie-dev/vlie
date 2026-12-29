//! tests: J28023 name-not-visible-in-module
//! options: -Xdoclint:reference
//! verdict: javac 25.0.5 reject h=629ada41c228071d compiler.err.dc.ref.not.found@6:12 compiler.err.dc.ref.not.found@7:11 compiler.err.dc.ref.not.found@8:11 compiler.err.dc.ref.not.found@9:11

// ===== file: n/module-info.java =====
/** {@link java.base/java.util.logging.Logger}
 * {@link java.logging/Logger}
 * {@link java.base/String}
 * {@link java.base/java.util.logging}
 */
//~^^^^^ J28023 name-not-visible-in-module
//~^^^^^ J28023 name-not-visible-in-module
//~^^^^^ J28023 name-not-visible-in-module
//~^^^^^ J28023 name-not-visible-in-module
module n { requires java.logging; }
