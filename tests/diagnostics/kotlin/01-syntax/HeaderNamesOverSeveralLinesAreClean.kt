//! tests: K01032 separator-on-next-line
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=ed86558347d3a264
// The dot and the star of a name in the header may stand on the next line.
package first
    .second

import kotlin.collections
    .List
import kotlin.collections.
    *

fun first(list: List<Int>): Set<Int> = setOf(list.first())
