//! tests: J33023 automatic-modules-export-one-package-without-jdk
//! workspace-classpath: no-jdk
//! options: --add-modules first,second
//! compilation: J25007 J25007 J33023 J33062
//! verdict: javac 27.0.1.1 reject h=d97a0a3c8501cceb compiler.err.package.clash.from.requires@0:0 compiler.err.package.clash.from.requires@0:0 compiler.err.package.clash.from.requires.in.unnamed@0:0
// ===== file: modulepath/first/pkg/A.java =====
package pkg; public class A {}
// ===== file: modulepath/second/pkg/B.java =====
package pkg; public class B {}
// ===== file: C.java =====
class C {}
