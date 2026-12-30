//! tests: J28033 module-not-found
//! options: -Xdoclint:reference
//! verdict: javac 27.0.1.1 accept h=4c6bf507b217803b compiler.warn.dc.ref.in.missing.module@5:18

/** Holds {@link no.mod/java.lang.Object}. */
//~^ J28033 module-not-found
class DocRefInMissingModule {}
