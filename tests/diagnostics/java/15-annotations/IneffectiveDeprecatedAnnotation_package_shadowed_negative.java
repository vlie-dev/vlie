//! tests: J15017 package-annotation-not-java-lang-deprecated
//! expect: none
//! xlint: deprecation
//! verdict: javac 27.0.1.1 accept h=0c30f80d08e122fd
// ===== file: b/Deprecated.java =====
package b;

public @interface Deprecated {}
// ===== file: b/package-info.java =====
@Deprecated
package b;
