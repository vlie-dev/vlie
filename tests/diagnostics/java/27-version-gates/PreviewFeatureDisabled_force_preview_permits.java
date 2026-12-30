//! tests: J27011 forced-preview-permits
//! options: -XDforcePreview
//! verdict: javac 27.0.1.1 reject h=c94b02d235e5a5d2 compiler.err.preview.feature.disabled.plural(compiler.misc.feature.sealed.classes,-)@6:1
// Forced preview gates sealed classes at the modifier, and the `permits`
// clause is in the grammar of the release all the same.
sealed interface Shape permits Circle, Square {}
//~^ J27011
final class Circle implements Shape {}
non-sealed class Square implements Shape {}
