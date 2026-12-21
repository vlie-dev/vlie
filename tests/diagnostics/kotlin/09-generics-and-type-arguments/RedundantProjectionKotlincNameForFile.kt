//! expect: none
@file:Suppress("REDUNDANT_PROJECTION")

class Consumer<in T>

fun first(): Consumer<in String>? = null

fun second(): Consumer<in String>? = null
