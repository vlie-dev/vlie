//! tests: J15017 package-deprecation-suppressed
//! expect: none
//! xlint: deprecation
//! verdict: javac 25.0.5 accept h=2b1b1919aed35894
// ===== file: a/package-info.java =====
@Deprecated @SuppressWarnings("deprecation")
package a;
