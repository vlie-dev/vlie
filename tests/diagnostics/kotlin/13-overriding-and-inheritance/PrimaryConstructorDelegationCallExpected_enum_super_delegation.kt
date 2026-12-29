//! tests: K13019 enum-super-delegation
enum class Color(val rgb: Int) {
    RED(0xFF0000);

    constructor() : super()
                 // ^^^^^^^ K24003
                 // ^^^^^^^ K13019
}
