//! verdict: javac 27.0.1.1 reject h=7d8c12e62643ba39 compiler.err.import.module.does.not.read@6:1
// ===== file: a/module-info.java =====
module a {}
// ===== file: a/p/C.java =====
package p;
import module java.sql;
//~^ J25012 platform-module-not-read
class C {}
