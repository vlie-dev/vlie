//! expect: none
enum class Color(val rgb: Int) {
    BLACK(),
    RED(0xFF0000);

    constructor() : this(0x000000)
}
