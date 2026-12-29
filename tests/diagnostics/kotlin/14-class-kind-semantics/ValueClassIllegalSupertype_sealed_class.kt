sealed class S

@JvmInline
value class V(val x: Int) : S() //~ K14026 sealed-class
