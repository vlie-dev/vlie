//! verdict: kotlinc 2.4.20 reject h=cda8ee043e2b4fdd OVERLOAD_RESOLUTION_AMBIGUITY@19:11 NONE_APPLICABLE@20:14 UNRESOLVED_REFERENCE@20:19 OVERLOAD_RESOLUTION_AMBIGUITY@21:13 CANNOT_INFER_PARAMETER_TYPE@21:30
// A class of a library is as ambiguous beside another library's or the source's
// own as two source classes are. A mapped Java class is no rival of its Kotlin
// one, and a call of `ArrayList` finds the constructors that `kotlin.collections`
// gives every file.
// ===== file: a.kt =====
package a

class Date
object Locale
// ===== file: main.kt =====
package app

import a.*
import java.sql.*
import java.util.*
import kotlin.collections.*

val date: Date? = null //~ K06008 star-imported-binary
val static = Date.from(null) //~ K06008 star-imported-binary
val values: ArrayList<Int> = arrayListOf() //~ K06008 star-imported-binary
val built = ArrayList<Int>()
val list: List<Int> = listOf()
val map: MutableMap<Int, Int> = HashMap()
val entry: Map.Entry<Int, Int>? = null
val timestamp: Timestamp? = null
val locale = Locale
