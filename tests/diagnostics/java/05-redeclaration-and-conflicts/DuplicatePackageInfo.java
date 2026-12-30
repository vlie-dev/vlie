//! tests: J05015 second-package-info-of-a-package
//! verdict: javac 27.0.1.1 accept h=fd4e8d3042822e9c compiler.warn.pkg-info.already.seen@6:9
// ===== file: p/package-info.java =====
package p;
// ===== file: package-info.java =====
package p;
//      ^ J05015 second-package-info-of-a-package
