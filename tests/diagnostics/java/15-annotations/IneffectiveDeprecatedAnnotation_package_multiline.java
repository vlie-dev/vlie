//! tests: J15017 deprecated-package-declaration
//! xlint: deprecation
//! verdict: javac 25.0.5 accept h=c7c7703e17d34a8a compiler.warn.deprecated.annotation.has.no.effect(-,kindname.package)@7:5
// ===== file: d/e/package-info.java =====
@Deprecated
package d
    .e;
//  ^ J15017 deprecated-package-declaration
