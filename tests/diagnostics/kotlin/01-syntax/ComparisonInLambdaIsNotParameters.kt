//! expect: none
//! verdict: kotlinc 2.4.20 accept h=e5092f7b0f0173c8 CAST_NEVER_SUCCEEDS@7:8 CAST_NEVER_SUCCEEDS@12:8
fun check(value: Boolean): Boolean = value

val less: (Int) -> Any = {
    check(it < 1)
    it as? (Int) -> Int ?: it
}

val greater: (Int) -> Any = {
    check(it > 1)
    it as? (Int) -> Int ?: it
}

val typed = { entries: Map<String, (Int) -> List<Int>>, limit: Int -> entries.size > limit }
