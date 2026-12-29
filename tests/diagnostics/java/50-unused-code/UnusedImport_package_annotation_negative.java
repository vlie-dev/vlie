//! tests: J50001 import-used
//! expect: none
//! verdict: javac 27.0.1.1 accept h=8b629d90311b6e54
// ===== file: a/Marker.java =====
package a;

import java.lang.annotation.ElementType;
import java.lang.annotation.Target;

@Target(ElementType.PACKAGE)
public @interface Marker {}
// ===== file: p/package-info.java =====
// The package declaration's annotation names the import, so it is used.
@Marker
package p;

import a.Marker;
