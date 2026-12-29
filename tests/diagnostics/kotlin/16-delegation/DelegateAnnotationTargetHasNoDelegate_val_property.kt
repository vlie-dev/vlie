//! tests: K16004 val-property
annotation class MyAnno

class Holder {
    @delegate:MyAnno
 // ^^^^^^^^^^^^^^^^ K16004
    val value: Int = 1
}
