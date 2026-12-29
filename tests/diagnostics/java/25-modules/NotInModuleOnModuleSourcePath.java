//! tests: J25046 file-outside-every-module-directory
//! verdict: javac 27.0.1.1 reject h=679d0a727ae31f2c compiler.err.not.in.module.on.module.source.path@10:1
// ===== file: m/module-info.java =====
module m {}
// ===== file: m/p/A.java =====
package p;

class A {}
// ===== file: C.java =====
package q;
//~^ J25046 file-outside-every-module-directory

class C {}
