//! tests: J28033 other-names-do-not-suppress
//! options: -Xdoclint:reference
//! verdict: javac 27.0.1.1 accept h=bd50fe6e1ccc4f9e compiler.warn.dc.ref.in.missing.module@5:18 compiler.warn.dc.ref.in.missing.module@10:18

/** Holds {@link no.a/java.lang.Object}. */
//~^ J28033 other-names-do-not-suppress
@SuppressWarnings("all")
class DocRefInMissingModuleSuppressed {}

/** Holds {@link no.b/java.lang.Object}. */
//~^ J28033 other-names-do-not-suppress
@SuppressWarnings("doclint:syntax")
class Second {}
