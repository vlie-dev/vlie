//! tests: J25005 opens-and-exports-one-package
//! expect: none
//! verdict: javac 27.0.1.1 accept h=47050a47a8521eee
// ===== file: m/module-info.java =====
module m { exports p; opens p; }
// ===== file: m/p/A.java =====
package p; public class A {}
