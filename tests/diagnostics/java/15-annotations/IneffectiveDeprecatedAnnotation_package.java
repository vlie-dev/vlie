//! tests: J15017 deprecated-package-declaration
//! xlint: deprecation
//! verdict: javac 27.0.1.1 accept h=0d5b97bdf0268036 compiler.warn.deprecated.annotation.has.no.effect(-,kindname.package)@6:9
// ===== file: c/package-info.java =====
@java.lang.Deprecated(forRemoval = true) @SuppressWarnings("unchecked")
package c;
//      ^ J15017 deprecated-package-declaration
