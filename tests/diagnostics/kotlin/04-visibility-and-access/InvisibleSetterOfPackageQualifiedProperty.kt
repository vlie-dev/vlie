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
