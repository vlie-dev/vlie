interface Labeled

enum class Status : Labeled { OPEN, CLOSED }
enum class Priority : Labeled { LOW, HIGH }

fun compare(a: Status, b: Priority): Boolean = a == b
                                            // ^^^^^^ K14030 common-interface
