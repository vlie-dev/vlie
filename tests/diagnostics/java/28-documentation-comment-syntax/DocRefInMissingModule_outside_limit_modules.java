//! tests: J28033 module-outside-limit-modules
//! options: -Xdoclint:reference --limit-modules java.logging
//! verdict: javac 27.0.1.1 accept h=b05ee87804ddf652 compiler.warn.dc.ref.in.missing.module@5:44

/** Holds {@link java.logging/} and {@link java.sql/}. */
//~^ J28033 module-outside-limit-modules
class OutsideLimit {}
