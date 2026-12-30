//! expect: none
//! module-source-path: none
//! verdict: javac 27.0.1.1 accept h=6b91acbebd16c79e
// ===== file: src/main/java/module-info.java =====
// MODULE: :main ->
module m { exports p; }
// ===== file: src/main/java/p/A.java =====
// MODULE: :main ->
package p; public class A {}
// ===== file: src/test/java/p/ATest.java =====
// MODULE: :test -> :main
package p; public class ATest {}
