//! tests: K29001 generated-source
//! options: -Wextra
//! tests: K09018 off-in-generated-source
// ===== file: build/generated/source/kapt/main/Emitted.kt =====
class Consumer<in T>
class S
fun emitted(): Consumer<in S>? = null

fun flags() {
    val never = 1
    val flag: Int = "text"
    //~^ K08001 kept-in-generated-source
}
