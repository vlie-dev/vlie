//! expect: none
//! verdict: kotlinc 2.4.20 accept h=cc3187ae608d2fd0
//! tests: K16011 modifier-named-argument
//! tests: K16008 modifier-named-argument
//! tests: K16009 modifier-named-argument
const val abstract = 1
const val expect = 2
const val const = 3

annotation class Tag(val value: Int)

class Holder {
    @Tag(abstract)
    val first: Int by lazy { 1 }

    @Tag(expect)
    val second: Int by lazy { 2 }

    @Tag(const)
    val third: Int by lazy { 3 }
}
