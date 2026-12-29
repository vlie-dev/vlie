//! tests: K13016 binary
class A : java.lang.String() //~ K13016 binary

class B : kotlin.Pair<Int, Int>(1, 2) //~ K13016 binary

class C : java.util.concurrent.TimeUnit //~ K13016 binary

class D : java.lang.Deprecated //~ K13016 binary

class E : kotlin.DeprecationLevel //~ K13016 binary
