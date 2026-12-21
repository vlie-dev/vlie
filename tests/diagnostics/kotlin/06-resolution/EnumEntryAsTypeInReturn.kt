enum class Dir { NORTH, SOUTH }

fun go(d: Dir): Dir.NORTH = d
                 // ^^^^^ K06003
