enum class Color(val rgb: Int) {
    RED(0xFF0000);

    constructor() {
 // ^^^^^^^^^^^ K13012
    }
}
