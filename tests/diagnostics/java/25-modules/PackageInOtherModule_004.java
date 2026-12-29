//! expect: none
//! verdict: javac 27.0.1.1 reject h=0ce3951175683ddc compiler.err.cant.access(compiler.misc.cant.resolve.modules,-)@0:0 compiler.err.package.clash.from.requires.in.unnamed@0:0 compiler.err.module.name.mismatch@8:1 compiler.err.module.name.mismatch@8:8 compiler.err.duplicate.module@12:1 compiler.err.module.name.mismatch@12:8
// A test source root carrying its own `module-info.java` that repeats the
// main source root's module name describes one module in two places — the
// build patches the two together at test-compile time — so a package shared
// between them is not a split package.
// ===== file: main/module-info.java =====
module a { exports p; }
// ===== file: main/p/A.java =====
package p; public class A {}
// ===== file: test/module-info.java =====
module a { exports p; }
// ===== file: test/p/ATest.java =====
package p; public class ATest {}
