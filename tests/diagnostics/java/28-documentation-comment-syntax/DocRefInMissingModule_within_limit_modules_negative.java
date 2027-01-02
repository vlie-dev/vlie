//! tests: J28033 module-within-limit-modules
//! expect: none
//! options: -Xdoclint:reference --limit-modules java.sql
//! verdict: javac 27.0.1.1 accept h=b1f7cca6fefa168d

/** Holds {@link java.logging/} and {@link java.sql/}. */
class WithinLimit {}
