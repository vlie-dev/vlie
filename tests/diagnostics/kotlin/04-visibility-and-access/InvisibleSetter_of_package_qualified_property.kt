//! verdict: kotlinc 2.4.20 reject h=4a589d8ad0adb85e INVISIBLE_SETTER@15:19
//! tests: K04003 of-package-qualified-property
// ===== file: values.kt =====
package sample.values

var total = 0
    private set

var writable = 0

// ===== file: use.kt =====
package consumer

fun write() {
    sample.values.total = 1 //~ K04003
    sample.values.writable = 1
}
