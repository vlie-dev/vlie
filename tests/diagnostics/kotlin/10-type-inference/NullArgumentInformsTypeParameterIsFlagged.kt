fun <T> pick(first: T, second: T): T = first

fun mismatched(): Int {
    val picked = pick(null, 1)
    val text: String = picked
                    // ^^^^^^ K08001 null-and-int-resolve-to-int-or-null
    return 0
}
