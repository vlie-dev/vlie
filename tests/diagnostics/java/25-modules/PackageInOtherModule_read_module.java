//! verdict: javac 27.0.1.1 reject h=5193b6fe443cbcd6 compiler.err.package.in.other.module@9:1
// ===== file: a/module-info.java =====
module a { exports x; }
// ===== file: a/x/A.java =====
package x; public class A {}
// ===== file: b/module-info.java =====
module b { requires a; }
// ===== file: b/x/B.java =====
package x; public class B {}
//~^ J25016 package-exported-by-a-read-module
