//! expect: none
interface Base

interface Middle : Base

open class Impl : Middle

class Leaf : Impl()
