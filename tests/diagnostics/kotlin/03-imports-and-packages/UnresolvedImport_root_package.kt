//! from: compiler/testData/diagnostics/tests/imports/RootPackageImportsA.kt
//! verdict: kotlinc 2.5.0 reject h=6afe985234e447b4 UNRESOLVED_IMPORT@20:8
// ===== file: root.kt =====
class Rooted
typealias RootedAlias = Rooted
fun rootedFunction(): Rooted = Rooted()
val rootedProperty: Int = 1
fun Rooted.rootedExtension(): Int = 2
// ===== file: q/Use.kt =====
// A file of a named package imports what the root package declares by its
// name alone.
package q

import Rooted
import RootedAlias
import rootedExtension
import rootedFunction
import rootedFunction as make
import rootedProperty
import rootedNowhere
//~^ K03001 root-package

fun use(alias: RootedAlias): Rooted =
    if (alias.rootedExtension() == rootedProperty) make() else rootedFunction()
