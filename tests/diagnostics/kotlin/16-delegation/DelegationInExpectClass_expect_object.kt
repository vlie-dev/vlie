//! tests: K16005 expect-object
interface Named
object Impl : Named

expect object Holder : Named by Impl //~ K16005
