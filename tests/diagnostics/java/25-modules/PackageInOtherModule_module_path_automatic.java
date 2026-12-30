//! verdict: javac 27.0.1.1 reject h=064df6d50174525d compiler.err.package.in.other.module@7:1
// ===== file: modulepath/auto/pkg/A.java =====
package pkg; public class A {}
// ===== file: m/module-info.java =====
module m { requires auto; }
// ===== file: m/pkg/C.java =====
package pkg; class C {}
//~^ J25016 package-exported-by-automatic-module
