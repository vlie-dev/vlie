//! tests: J11001 kotlin-default-constructor
// ===== file: Common.kt =====
// MODULE: common ->
expect class Platform(a: Int = 0)
expect class Required(a: Int)
// ===== file: Jvm.kt =====
// MODULE: jvm -> refines:common
actual class Platform actual constructor(a: Int)
actual class Required actual constructor(a: Int)
// ===== file: Use.java =====
// MODULE: jvm -> refines:common
class Use {
    Platform inherited = new Platform();
    Required required = new Required();
//                      ^ J11001 kotlin-default-constructor
}
