//! tests: J15017 deprecated-package-declaration
//! xlint: deprecation
//! verdict: javac 25.0.5 accept h=2974e030ae536fcd compiler.warn.deprecated.annotation.has.no.effect(-,kindname.package)@6:10
// ===== file: a/b/package-info.java =====
@Deprecated
package a.b;
//       ^ J15017 deprecated-package-declaration
