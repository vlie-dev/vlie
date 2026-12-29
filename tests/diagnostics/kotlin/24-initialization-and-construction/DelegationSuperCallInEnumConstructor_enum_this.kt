//! tests: K24003 enum-this
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=77306797e98be7e6
enum class Size(val n: Int) {
    SMALL(1);

    constructor() : this(0)
}
