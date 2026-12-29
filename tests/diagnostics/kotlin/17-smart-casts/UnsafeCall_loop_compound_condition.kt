//! verdict: kotlinc 2.4.20 accept h=769b6858e05297b1
//! expect: none
//! tests: K12004 loop-compound-condition
fun doCondition(next: () -> String?): Int {
    var value: String?
    do {
        value = next()
    } while (value == null || value.isEmpty())
    return value.length
}

fun whileCondition(input: String?, again: Boolean): Int {
    var value = input
    while (value == null || again) { value = "" }
    return value.length
}

fun twoValues(input: String?, next: String?): Int {
    var value = input
    var other = next
    do {
        value = input
        other = next
    } while (value == null || other == null)
    return value.length + other.length
}

fun whileConjunction(value: String?, repeat: Boolean): Int {
    while (value != null && repeat) { return value.length }
    return 0
}
