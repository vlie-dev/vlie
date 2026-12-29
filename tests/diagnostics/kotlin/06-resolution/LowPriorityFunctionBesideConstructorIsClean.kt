//! tests: K06008 low-priority-constructor
//! varies: the low-priority function competes with a constructor, and wins where it alone applies.
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=e1bcfd0217605235 ERROR_SUPPRESSION@5:36
@file:Suppress("INVISIBLE_MEMBER", "INVISIBLE_REFERENCE")

import kotlin.internal.LowPriorityInOverloadResolution

class OldDay

class Day(val year: Int, val month: Int, val zone: String = "")

@LowPriorityInOverloadResolution
fun Day(year: Int, month: Int): OldDay = OldDay()

@LowPriorityInOverloadResolution
fun Day(year: Int): OldDay = OldDay()

val constructed: Int = Day(2000, 1).year

val converted: OldDay = Day(2000)
