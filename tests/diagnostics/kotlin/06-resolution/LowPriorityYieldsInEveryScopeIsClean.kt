//! tests: K06008 low-priority-implicit-receiver
//! tests: K06008 low-priority-callback
//! varies: the low-priority function is a member of an implicit receiver, takes a callback, or is an extension.
//! expect: none
//! verdict: kotlinc 2.5.0 accept h=85bf52ecd0b596cc ERROR_SUPPRESSION@6:36 RETURN_VALUE_NOT_USED_COERCION@26:37 RETURN_VALUE_NOT_USED_COERCION@39:61 RETURN_VALUE_NOT_USED_COERCION@51:53
@file:Suppress("INVISIBLE_MEMBER", "INVISIBLE_REFERENCE")

import kotlin.internal.LowPriorityInOverloadResolution

class Near

class Far

class Box {
    @LowPriorityInOverloadResolution
    fun open(value: Any): Near = Near()

    @LowPriorityInOverloadResolution
    fun each(block: (String) -> Unit): Near = Near()

    fun besideLocal(): Far {
        fun open(value: Int): Near = Near()
        return open("a")
    }

    fun callback(): Far = each { it.length }
}

class Outer {
    fun open(value: String): Far = Far()
}

fun open(value: String): Far = Far()

fun each(block: (String) -> Unit): Far = Far()

fun implicitReceiver(box: Box): Far = with(box) { open("a") }

fun implicitCallback(box: Box): Far = with(box) { each { it.length } }

fun outerReceiver(box: Box, outer: Outer): Far = with(outer) { with(box) { open("a") } }

fun onlyLowPriority(box: Box): Near = with(box) { open(1) }

@LowPriorityInOverloadResolution
fun Near.go(block: (Int) -> Unit): Near = this

class Scope {
    fun go(block: (Int) -> Unit): Far = Far()

    fun use(near: Near): Far = with(near) { go { it + 1 } }
}
