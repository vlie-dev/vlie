package p

abstract class Shape

fun make() {
    p.Shape() //~ K14031 qualified-call
}
