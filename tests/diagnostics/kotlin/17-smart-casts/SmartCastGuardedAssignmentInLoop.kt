//! verdict: kotlinc 2.4.20 reject h=4be94671491d7761 UNSAFE_CALL@27:27
class Attempt(val count: Int)

fun evaluate(action: () -> Boolean): Int {
    var attempt: Attempt? = null
    while (true) {
        if (action()) {
            return 0
        } else {
            if (attempt == null) {
                attempt = Attempt(1)
            }
            return attempt.count
        }
    }
}

fun evaluateNullable(action: () -> Boolean, next: Attempt?): Int {
    var attempt: Attempt? = null
    while (true) {
        if (action()) {
            return 0
        } else {
            if (attempt == null) {
                attempt = next
            }
            return attempt.count //~ K12004
        }
    }
}
