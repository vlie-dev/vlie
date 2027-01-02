//! tests: J28023 module-alone-resolved
//! expect: none
//! options: -Xdoclint:reference
//! verdict: javac 27.0.1.1 accept h=1bdc5c193ce32509

// ===== file: m/module-info.java =====
/** Holds {@link java.logging}. */
module m { requires java.sql; }
