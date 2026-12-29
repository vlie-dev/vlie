@JvmInline
value class Id(val v: Int) {
    val y: Int = 0
     // ^ K14024 initializer
}
