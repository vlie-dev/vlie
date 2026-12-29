//! verdict: javac 27.0.1.1 reject h=939a83c1fa5265f4 compiler.err.duplicate.annotation.missing.container@11:9
// A repeat of a *nested* `@interface`. Locating the declaration matched only
// the outermost segment of the annotation type's class path, so every check
// that has to read the declaration — here @Repeatable — bailed silently for a
// nested annotation type and the repeat went unreported.
class Outer {
	@interface Marker {
	}

	@Outer.Marker
	@Outer.Marker
//~^ J15006 nested-annotation-type
	int f;
}
