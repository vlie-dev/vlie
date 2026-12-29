//! tests: K16005 nested-class
interface Named
object Impl : Named

expect class Outer {
    class Nested : Named by Impl //~ K16005
}
