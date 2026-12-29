//! tests: K13019 enum-no-delegation
enum class Color(val rgb: Int) {
    RED(0xFF0000);

    constructor() {
 // ^^^^^^^^^^^ K13019
    }
}
