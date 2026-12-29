//! varies: the ordinary function is in a farther scope level than the low-priority one.
//! expect: none
@file:Suppress("INVISIBLE_MEMBER", "INVISIBLE_REFERENCE")

import kotlin.internal.LowPriorityInOverloadResolution

class Near

class Far

class Box {
    @LowPriorityInOverloadResolution
    fun put(value: Any): Near = Near()

    @LowPriorityInOverloadResolution
    fun String.wrapped(): Near = Near()

    @LowPriorityInOverloadResolution
    fun open(value: Any): Near = Near()

    fun extension(): Far = "a".wrapped()

    fun bare(): Far = open("a")

    fun onlyNear(): Near = open(1)
}

fun Box.put(value: String): Far = Far()

fun String.wrapped(): Far = Far()

fun open(value: String): Far = Far()

val extension: Far = Box().put("a")

val member: Near = Box().put(1)
