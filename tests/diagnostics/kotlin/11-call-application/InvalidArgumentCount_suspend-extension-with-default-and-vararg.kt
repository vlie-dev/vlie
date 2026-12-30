//! tests: K11002 suspend-extension-with-default-and-vararg
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=3c76b801a3df5eaf
class Holder(var count: Int)

suspend fun Holder.collect(value: Int = count, vararg values: Int): IntArray {
    if (value == 0) return intArrayOf(value)
    return values
}

suspend fun call(holder: Holder): IntArray {
    holder.count = 1
    return holder.collect()
}
