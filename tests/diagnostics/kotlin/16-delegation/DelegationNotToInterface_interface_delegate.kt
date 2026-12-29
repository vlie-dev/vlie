//! expect: none
//! tests: K16001 interface-delegate
//! tests: K16002 class-delegation
//! tests: K16005 non-expect-class
interface Named {
    fun name(): String
}

class Wrapper(n: Named) : Named by n
