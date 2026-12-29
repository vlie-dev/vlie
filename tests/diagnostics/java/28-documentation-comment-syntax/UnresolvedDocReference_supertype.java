//! tests: J28023 supertype-does-not-resolve
//! options: -Xdoclint:reference
//! verdict: javac 27.0.1.1 reject h=52a1e9d724fa7fff compiler.err.dc.ref.not.found@5:18 compiler.err.doesnt.exist@6:55

/** Holds {@link #inherited()}. */
class UnresolvedDocReferenceSupertype extends com.nope.Base {}
//~^ J06001
