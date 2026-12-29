//! tests: K06008 low-priority-farther-scope
//! varies: the ordinary function is in a farther scope level than the low-priority one.
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=78fcbc544a00686d ERROR_SUPPRESSION@5:36 EXTENSION_SHADOWED_BY_MEMBER@30:9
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
