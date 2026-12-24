//! expect: none
fun unsignedBitwiseResults() {
    val result = 3uL and (1u or 2u)
    val color = (0xFFFF0000uL xor (1u + 2u)).toLong()
    println(result)
    println(color)
}
