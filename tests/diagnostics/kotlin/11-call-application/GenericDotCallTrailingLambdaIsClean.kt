//! expect: none
//! verdict: kotlinc 2.5.0 accept h=80a1331a0378eb74
class Box {
    fun <T> call(f: () -> T): T = f()
}
val result = Box().call<Int>()
    { 2 }
val safe = (null as Box?)?.call<Int>()
    { 3 }
