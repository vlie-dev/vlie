//! expect: none
@file:Suppress("K09018")

class Consumer<in T>

fun f(): Consumer<in String>? = null

fun g(): Consumer<in String>? = null
