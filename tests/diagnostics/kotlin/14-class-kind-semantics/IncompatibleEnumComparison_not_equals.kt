enum class Direction { NORTH, SOUTH }
enum class Weekday { MON, TUE }

fun compare(a: Direction, b: Weekday): Boolean = a != b
                                              // ^^^^^^ K14030 not-equals
