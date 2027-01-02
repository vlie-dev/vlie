//! tests: J28033 other-names-do-not-suppress
//! tests: J28033 suppressed-by-doclint-name
//! options: -Xdoclint:reference
//! verdict: javac 27.0.1.1 accept h=b5ce5aa7ef926453 compiler.warn.dc.ref.in.missing.module@6:18

/** Holds {@link missing.first/java.lang.Object}. */
//~^ J28033 other-names-do-not-suppress
@SuppressWarnings("-Xdoclint")
class Unsuppressed {}

/** Holds {@link missing.second/java.lang.Object}. */
@SuppressWarnings("doclint:reference")
class Suppressed {}
