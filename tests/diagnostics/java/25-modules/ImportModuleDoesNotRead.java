//! verdict: javac 27.0.1.1 reject h=20dd9cb9a8b9aee5 compiler.err.import.module.does.not.read@8:1
// ===== file: b/module-info.java =====
module b {}
// ===== file: a/module-info.java =====
module a {}
// ===== file: a/p/C.java =====
package p;
import module b;
//~^ J25012 source-module-not-read
class C {}
