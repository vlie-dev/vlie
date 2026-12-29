//! tests: K16005 later-specifier
interface First
interface Second
object Impl : Second

expect class Holder : First, Second by Impl //~ K16005
