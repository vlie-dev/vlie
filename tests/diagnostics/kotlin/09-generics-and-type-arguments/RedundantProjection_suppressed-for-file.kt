//! verdict: kotlinc 2.4.20 accept h=6126f4de83f3f573 REDUNDANT_PROJECTION@8:19 REDUNDANT_PROJECTION@10:19
//! tests: K09018 suppressed-for-file
//! expect: none
@file:Suppress("K09018")

class Consumer<in T>

fun f(): Consumer<in String>? = null

fun g(): Consumer<in String>? = null
