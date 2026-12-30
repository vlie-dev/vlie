//! verdict: kotlinc 2.4.20 reject h=b2101de0f6f510ae INITIALIZER_TYPE_MISMATCH@15:26
//! tests: K08001 package-qualified-property
// ===== file: values.kt =====
package sample.values

val answer: Int = 42

// ===== file: use.kt =====
package consumer

class Local(val answer: String)

fun use() {
    val accepted: Int = sample.values.answer
    val rejected: String = sample.values.answer //~ K08001
}

fun shadow(sample: Local) {
    val accepted: String = sample.answer
}
