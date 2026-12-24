//! tests: K50001 unresolved-import
package app

import lib.Nope
//~^ K03001

fun use() {}
