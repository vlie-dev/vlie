annotation class Tag

fun make() {
    class Local(@delegate:Tag val value: Int)
//              ^^^^^^^^^^^^^ K16004 local-class-property
}
