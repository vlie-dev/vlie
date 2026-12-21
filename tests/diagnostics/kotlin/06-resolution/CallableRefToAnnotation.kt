annotation class Marker

fun f() {
    val ref = ::Marker
           // ^^^^^^^^ K06012
}
