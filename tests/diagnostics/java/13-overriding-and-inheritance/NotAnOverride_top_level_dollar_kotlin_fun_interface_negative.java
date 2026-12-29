//! kotlin-module-name: example
//! tests: J13012 top-level-dollar-kotlin-interface
//! expect: none
//! verdict: javac 27.0.1.1 accept h=40bf9747675ee082
// ===== file: example/GcTrigger.kt =====
package example
fun interface GcTrigger {
    fun runGc()
}
// ===== file: example/GcTrigger$Default.java =====
package example;
public final class GcTrigger$Default implements GcTrigger {
    @Override public void runGc() {}
}
