//! expect: none
//! tests: K14027 secondary-constructor
enum class Color(val rgb: Int) {
    BLACK(),
    RED(0xFF0000);

    constructor() : this(0x000000)
}
