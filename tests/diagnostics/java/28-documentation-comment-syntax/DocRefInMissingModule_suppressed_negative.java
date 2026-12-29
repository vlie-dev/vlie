//! tests: J28033 suppressed-by-doclint-name
//! expect: none
//! options: -Xdoclint:reference
//! verdict: javac 25.0.5 accept h=c8e4004f204163bb

/** Holds {@link no.a/java.lang.Object}. */
@SuppressWarnings("doclint")
class Negative {}

/** Holds {@link no.b/java.lang.Object}. */
@SuppressWarnings("doclint:syntax,reference")
class Second {}
