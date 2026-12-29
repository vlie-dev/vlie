//! tests: K16001 analysis-continues
//! tests: K16002 analysis-continues
//! tests: K16005 analysis-continues
interface Named
object Impl : Named
open class Base

class Wrapper(b: Base) : Base by b //~ K16001

interface Derived : Named by Impl //~ K16002

expect class Holder : Named by Impl //~ K16005

fun after() = missing() //~ K06004
