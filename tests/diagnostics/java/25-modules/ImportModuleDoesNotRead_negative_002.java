//! tests: J25012 read-through-requires-transitive
//! expect: none
//! verdict: javac 27.0.1.1 accept h=f477bd00efaccab3
// ===== file: a/module-info.java =====
module a { requires java.se; }
// ===== file: a/p/C.java =====
package p;
import module java.sql;
class C {}
