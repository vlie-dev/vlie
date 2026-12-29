//! tests: K13001 acyclic-chain
//! expect: none
interface Base

interface Middle : Base

open class Impl : Middle

class Leaf : Impl()
