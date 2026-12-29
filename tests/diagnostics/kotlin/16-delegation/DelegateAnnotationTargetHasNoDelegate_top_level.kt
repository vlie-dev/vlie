//! tests: K16004 top-level
annotation class Tag

@delegate:Tag val value: Int = 1 //~ K16004
