//! expect: none
//! verdict: kotlinc 2.4.20 accept h=e7a9b961092239fe
//! tests: K06004 safe-cast-null-guard
interface Origin { val id: Int }
interface Detail { val label: String?; val number: Int }

fun afterGuard(value: Origin, stop: Boolean): Int {
    if ((value as? Detail)?.label == null || stop) return 0
    return value.id + value.number
}
