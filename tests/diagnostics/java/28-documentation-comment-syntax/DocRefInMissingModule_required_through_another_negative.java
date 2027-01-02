//! tests: J28033 module-resolved-and-not-read
//! expect: none
//! options: -Xdoclint:reference
//! verdict: javac 27.0.1.1 accept h=080d38c99fa74541

// ===== file: m/module-info.java =====
/** Holds {@link java.management.rmi/} and {@link java.naming/}.
 * java.management.rmi requires java.naming and not transitively.
 */
module m { requires java.management.rmi; }
