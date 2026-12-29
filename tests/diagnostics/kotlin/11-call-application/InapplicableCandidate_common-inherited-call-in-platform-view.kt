//! tests: K11003 common-inherited-call-in-platform-view
//! no-stdlib-modules: commonTest
//! verdict: kotlinc 2.4.20 reject h=e281f5090ffb53c8 ARGUMENT_TYPE_MISMATCH@21:27
// ===== file: p/Suite.kt =====
// MODULE: commonTest
package p

open class Base {
    fun checkName(name: String, expected: String) = name == expected
}

class Suite : Base() {
    fun run() = checkName("sample", "sample")
}
// ===== file: p/JvmSuite.kt =====
// MODULE: jvmTest -> refines:commonTest
package p

class JvmSuite : Base() {
    fun ok() = checkName("sample", "sample")
    fun bad() = checkName(1, "sample") //~ K11003
}
