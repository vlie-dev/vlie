//! tests: J11001 kotlin-default-constructor
// ===== file: Common.kt =====
// MODULE: common ->
expect class Platform(a: Int = 0)
// ===== file: Other.kt =====
// MODULE: other ->
actual class Platform actual constructor(a: Int)
// ===== file: Use.java =====
// MODULE: other ->
class Use {
    Platform platform = new Platform();
//                      ^ J11001 kotlin-default-constructor
}
