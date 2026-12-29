//! tests: J13012 top-level-dollar-kotlin-interface
//! expect: none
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
