//! tests: K16005 modifier-named-argument
//! expect: none
const val expect = 1

annotation class Tag(val value: Int)

interface Named
object Impl : Named

@Tag(expect)
class Holder : Named by Impl
