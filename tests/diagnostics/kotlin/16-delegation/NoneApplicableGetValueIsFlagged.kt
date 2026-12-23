object Wrong {
    fun getValue(): Int = 1
}

fun f() {
    val x by Wrong
          // ^^^^^ K16014
}
