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
