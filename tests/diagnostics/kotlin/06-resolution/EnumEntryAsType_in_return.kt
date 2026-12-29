//! verdict: kotlinc 2.4.20 reject h=9e8c05e5aa59b33e ENUM_ENTRY_AS_TYPE@5:21
//! tests: K06003 in-return
enum class Dir { NORTH, SOUTH }

fun go(d: Dir): Dir.NORTH = d
                 // ^^^^^ K06003
