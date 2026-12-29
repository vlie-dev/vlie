//! verdict: javac 27.0.1.1 reject h=cb3f9d8915e41daf compiler.err.import.module.not.found@6:1
// ===== file: a/module-info.java =====
module a {}
// ===== file: a/p/C.java =====
package p;
import module ghost.mod;
//~^ J25011 unknown-module-from-named-module
class C {}
