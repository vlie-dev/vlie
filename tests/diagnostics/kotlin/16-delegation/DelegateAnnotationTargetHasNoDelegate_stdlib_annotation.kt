//! tests: K16004 stdlib-annotation
class Holder {
    @delegate:Transient val value: Int = 1 //~ K16004
}
