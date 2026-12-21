//! tests: J15005 nested-annotation-shadows-class
//! expect: none
//! verdict: javac 25.0.5 accept h=baf9c6583dbcb098
// JLS 6.5.5.1: a simple type name written inside a class body resolves against
// the enclosing classes' member types before the package and the imports. Here
// `@Marker` is `Annot.Marker`, the nested @interface — not the top-level class
// that shares its simple name. Resolving annotation uses through the file
// import map alone bound it to the class and reported a phantom J15005.
class Marker {
}

class Annot {
	@interface Marker {
	}

	@Marker
	void m() {
	}
}
