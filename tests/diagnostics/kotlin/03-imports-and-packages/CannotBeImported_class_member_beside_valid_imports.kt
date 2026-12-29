//! verdict: kotlinc 2.4.20 reject h=3d4423471b756c42 CANNOT_BE_IMPORTED@7:21
package sample

import sample.Outer.Companion.make
import sample.Outer.Companion.Inside
import sample.Outer.Nested as Renamed
import sample.Outer.member //~ K03003 class-member-beside-valid-imports
import sample.Registry.inherited
import sample.Color.RED
import sample.Job

open class Base {
    fun inherited(): Int = 1
}

object Registry : Base()

enum class Color { RED }

class Outer {
    class Nested

    fun member(): Int = 1

    companion object {
        fun make(): Int = 1

        class Inside
    }
}

interface Job

fun Job(): Job = object : Job {}

fun use(job: Job): Int {
    val nested: Renamed = Renamed()
    val inside: Inside = Inside()
    val color: Color = RED
    val made: Job = Job()
    return make() + inherited()
}
