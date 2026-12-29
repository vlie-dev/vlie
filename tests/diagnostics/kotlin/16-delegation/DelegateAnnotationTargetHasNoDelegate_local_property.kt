//! tests: K16004 local-property
//! expect: none
annotation class Tag

fun use() {
    @delegate:Tag val value: Int = 1
}
