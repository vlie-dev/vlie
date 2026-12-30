//! tests: J05015 second-package-info-of-a-qualified-package
//! verdict: javac 27.0.1.1 accept h=59642d5ee8997acc compiler.warn.pkg-info.already.seen@11:10
// ===== file: a/b/C.java =====
package a.b;

class C {}
// ===== file: a/b/package-info.java =====
@Deprecated
package a.b;
// ===== file: other/package-info.java =====
package a.b;
//~^ J05015 second-package-info-of-a-qualified-package
