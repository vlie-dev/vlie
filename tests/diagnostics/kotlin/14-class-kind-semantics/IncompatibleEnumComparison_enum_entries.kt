enum class Color { RED, GREEN, BLUE }
enum class Size { SMALL, LARGE }

fun compare(): Boolean = Color.RED == Size.SMALL
                      // ^^^^^^^^^^^^^^^^^^^^^^^ K14030 enum-entries
