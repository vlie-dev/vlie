//! verdict: kotlinc 2.4.20 reject h=95ed2e0f0c90c0b7 UNRESOLVED_REFERENCE@5:17
// Kotlin hides JVM-only `INSTANCE` on `kotlin.Unit`; only Java callers
// resolve `Unit.INSTANCE`.
fun bad(): Unit {
    return Unit.INSTANCE //~ K06004
}
