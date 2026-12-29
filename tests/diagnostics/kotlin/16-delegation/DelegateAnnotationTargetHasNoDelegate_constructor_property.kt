//! tests: K16004 constructor-property
annotation class Tag

class Holder(@delegate:Tag val value: Int) //~ K16004
