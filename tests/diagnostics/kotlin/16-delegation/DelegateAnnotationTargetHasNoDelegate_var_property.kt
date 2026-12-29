//! tests: K16004 var-property
annotation class MyAnno

val topLevel: Int = 1

class Holder {
    @delegate:MyAnno
 // ^^^^^^^^^^^^^^^^ K16004
    var value: Int = 2
}
