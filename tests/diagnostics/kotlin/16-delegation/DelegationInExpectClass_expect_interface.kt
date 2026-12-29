//! tests: K16005 expect-interface
//! tests: K16002 expect-interface
interface Named
object Impl : Named

expect interface Holder : Named by Impl
//~^ K16002
//~^^ K16005
